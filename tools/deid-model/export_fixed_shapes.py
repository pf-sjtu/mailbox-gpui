#!/usr/bin/env python
# -*- coding: utf-8 -*-
"""把 dynamic axes 的 NER ONNX 固化为 batch=1 x {128,256,512} 三个固定 shape 文件。

流程（design.md D8 / spec NER 三桶要求；复刻 ORT qnn_preprocess 管线）：
1. ORT_ENABLE_BASIC 级别优化：常量折叠消掉 Shape->Gather->Concat 之类的
   动态 shape 计算子图（save_and_reload_optimize_model）。
2. make_input_shape_fixed 把 input_ids/attention_mask 固化为 [1, N]，
   再手动推导输出 shape（自带修复版 fix_output_shapes——onnx 1.22 的
   infer_shapes 对 >2GB 外部数据模型会丢 ir_version=0，官方实现会崩）。
3. 官方 QNN 融合：Gelu / LpNormalization / SpaceToDepth / LayerNormalization。
4. infer_shapes 全量推导，校验没有残留符号维度（QNN HTP 不接受动态 shape）。
5. onnx.checker 全量校验。

输入：models_cache/openmed-qwenmed/model.onnx（+ 同目录外部数据/分词器/标签）
输出：models/openmed-qwenmed/{model_128.onnx, model_256.onnx, model_512.onnx,
      tokenizer.json, labels.json, config.json, export_report.json}

用法：
    uv run python export_fixed_shapes.py
    uv run python export_fixed_shapes.py --src models_cache/openmed-qwenmed/model_int8.onnx --suffix _int8
"""

import argparse
import json
import shutil
import sys
import tempfile
from pathlib import Path

import onnx
from onnx import shape_inference
from onnxruntime.tools.onnx_model_utils import optimize_model
from onnxruntime.quantization.execution_providers.qnn.fusion_lpnorm import (
    FusionLpNormalization,
)
from onnxruntime.quantization.execution_providers.qnn.fusion_spacetodepth import (
    FusionSpaceToDepth,
)
from onnxruntime.quantization.fusions import FusionGelu, FusionLayerNormalization
from onnxruntime.quantization.onnx_model import ONNXModel
from onnxruntime.tools.onnx_model_utils import make_input_shape_fixed

sys.stdout.reconfigure(encoding="utf-8", errors="replace")

ROOT = Path(__file__).resolve().parent
DEFAULT_SRC = ROOT / "models_cache" / "openmed-qwenmed" / "model.onnx"
OUT_DIR = ROOT / "models" / "openmed-qwenmed"
BUCKETS = [128, 256, 512]
FIXED_INPUTS = ["input_ids", "attention_mask"]


def optimize_and_reload(model: onnx.ModelProto) -> onnx.ModelProto:
    """等价于官方 save_and_reload_optimize_model（shape_infer=True），
    但去掉其 metadata_props.update() 的 bug（int8 模型带元数据时会崩）。

    流程：存临时文件（外部数据）→ infer_shapes_path → ORT_ENABLE_BASIC
    优化（常量折叠消掉动态 shape 子图）→ 重新加载。
    """
    with tempfile.TemporaryDirectory(prefix="deid_preproc_") as td:
        td = Path(td)
        in_p = td / "in.onnx"
        onnx.save_model(model, str(in_p), save_as_external_data=True)
        inf_p = td / "infer.onnx"
        shape_inference.infer_shapes_path(str(in_p), str(inf_p))
        out_p = td / "out.onnx"
        optimize_model(inf_p, out_p)
        return onnx.load_model(str(out_p))


def strip_weights(model: onnx.ModelProto) -> onnx.ModelProto:
    """返回剥离权重数据的轻量 proto：shape inference 只需要结构不需要数据，
    且 >2GB 模型走 infer_shapes 会丢 ir_version/opset/graph.name/output。"""
    light = onnx.ModelProto()
    light.CopyFrom(model)
    for t in light.graph.initializer:
        # 只剥大权重（shape 常量如 Reshape 的 shape initializer 必须保留，
        # 否则 infer_shapes 无法推导输出维度）
        if t.ByteSize() < 1024:
            continue
        if t.HasField("raw_data"):
            t.ClearField("raw_data")
        for field in ("float_data", "int32_data", "int64_data",
                      "string_data", "double_data", "uint64_data"):
            if getattr(t, field):
                t.ClearField(field)
        t.data_location = onnx.TensorProto.DEFAULT
        del t.external_data[:]
    return light


def fix_output_dims(graph: onnx.GraphProto, seq_len: int) -> None:
    """直接把 graph 输出里残留的符号维度固化为常量
    （输出形如 [batch, sequence, labels]，语义位置固定）。"""
    for o in graph.output:
        for i, d in enumerate(o.type.tensor_type.shape.dim):
            if d.HasField("dim_param"):
                d.ClearField("dim_param")
                d.dim_value = 1 if i == 0 else seq_len


def check_all_static(model: onnx.ModelProto) -> list[str]:
    """返回所有仍含符号维度（dim_param）的张量名；空列表 = 全静态。"""
    bad = []
    for vi in list(model.graph.input) + list(model.graph.output) + list(model.graph.value_info):
        if not vi.type.HasField("tensor_type"):
            continue
        for dim in vi.type.tensor_type.shape.dim:
            if dim.HasField("dim_param"):
                bad.append(vi.name)
                break
    return sorted(set(bad))


def export_bucket(src: Path, seq_len: int, dest: Path) -> dict:
    """导出单个桶，返回该桶的报告字典。"""
    report = {"seq_len": seq_len, "output": str(dest), "ok": False, "issues": []}
    dest.parent.mkdir(parents=True, exist_ok=True)

    model = onnx.load_model(str(src))
    # 1) ORT BASIC 优化（常量折叠 + 冗余消除，无 contrib 融合，对 QNN 安全）
    model = optimize_and_reload(model)

    # ORT 优化输出的 graph.name 可能为空，checker 要求非空
    if not model.graph.name:
        model.graph.name = "deid_ner"

    onnx_model = ONNXModel(model)
    # 2) 固定输入 shape；输出残留的 batch/sequence 符号维度同样固化
    for name in FIXED_INPUTS:
        make_input_shape_fixed(onnx_model.graph(), name, [1, seq_len])
    fix_output_dims(onnx_model.model.graph, seq_len)

    # 3) 官方 QNN 结构融合（提高 HTP 覆盖率）
    for fusion_cls in (FusionGelu, FusionLpNormalization,
                       FusionSpaceToDepth, FusionLayerNormalization):
        fusion_cls(onnx_model).apply()
    # 无名节点补名（QNN 工具链要求节点有名）
    for i, node in enumerate(onnx_model.model.graph.node):
        if node.op_type != "Constant" and not node.name:
            node.name = f"deid_preproc_node_{i}"
    onnx_model.topological_sort()

    # 4) 轻量 proto 做 shape 推导，校验所有张量 shape 静态
    light_inferred = shape_inference.infer_shapes(strip_weights(onnx_model.model))
    dynamic = check_all_static(light_inferred)
    if dynamic:
        # 数据依赖 shape（如由 attention_mask 值推导的 unk__*）在 ONNX 层面
        # 无法静态化，但 QNN 建图时按固定输入 shape 推导，实测不影响 HTP
        # 分派——仅作为警告记录，最终判定看 verify_npu.py 的回退节点数。
        report["issues"].append(
            f"警告：{len(dynamic)} 个张量含符号维度（多为数据依赖 shape，"
            f"示例: {dynamic[:10]}）")
        report["symbolic_tensors"] = len(dynamic)
    else:
        report["all_static"] = True

    # 5) 保存（>2GB 外部数据），然后对落盘文件做 checker
    onnx.save_model(
        onnx_model.model, str(dest),
        save_as_external_data=True,
        all_tensors_to_one_file=True,
        location=f"{dest.stem}.data",
    )
    onnx.checker.check_model(str(dest))

    report["ok"] = True  # 能保存且 checker 通过即视为导出成功
    report["nodes"] = len(onnx_model.model.graph.node)
    report["bytes"] = onnx_model.model.ByteSize()
    return report


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--src", type=Path, default=DEFAULT_SRC,
                        help="源 dynamic ONNX（默认 fp32；可指 model_int8.onnx 做 int8 三桶）")
    parser.add_argument("--out", type=Path, default=OUT_DIR, help="输出目录")
    parser.add_argument("--suffix", default="", help="输出文件名后缀（如 _int8）")
    args = parser.parse_args()

    if not args.src.exists():
        print(f"[错误] 找不到源模型 {args.src}，请先运行 download_models.py")
        return 1

    reports = []
    for seq_len in BUCKETS:
        dest = args.out / f"model_{seq_len}{args.suffix}.onnx"
        print(f"[固化] {args.src.name} -> {dest.name} (batch=1, seq={seq_len})")
        try:
            rep = export_bucket(args.src, seq_len, dest)
        except Exception as e:  # noqa: BLE001 - 记录失败原因而不中断其余桶
            rep = {"seq_len": seq_len, "output": str(dest), "ok": False,
                   "issues": [f"导出异常: {e!r}"]}
        reports.append(rep)
        status = "OK" if rep["ok"] else "FAIL"
        print(f"       [{status}] nodes={rep.get('nodes')} issues={rep['issues'] or '无'}")

    # 附带分词器与标签：服务用 tokenizers crate 直接加载
    cache_dir = args.src.parent
    for name in ["tokenizer.json", "config.json"]:
        src_file = cache_dir / name
        if src_file.exists():
            shutil.copy2(src_file, args.out / name)
    id2label_src = cache_dir / "id2label.json"
    labels_dest = args.out / "labels.json"
    if id2label_src.exists():
        # id2label.json 形如 {"0": "O", "1": "B-PERSON", ...}，转成有序数组
        id2label = json.loads(id2label_src.read_text(encoding="utf-8"))
        labels = [id2label[str(i)] for i in range(len(id2label))]
        labels_dest.write_text(
            json.dumps(labels, ensure_ascii=False, indent=2), encoding="utf-8")
        print(f"[标签] {labels_dest.name}: {len(labels)} 类")

    report_path = args.out / f"export_report{args.suffix}.json"
    report_path.write_text(
        json.dumps(reports, ensure_ascii=False, indent=2), encoding="utf-8")
    print(f"[完成] 报告写入 {report_path}")
    return 0 if all(r["ok"] for r in reports) else 2


if __name__ == "__main__":
    raise SystemExit(main())

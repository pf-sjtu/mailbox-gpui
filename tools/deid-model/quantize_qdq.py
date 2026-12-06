#!/usr/bin/env python
# -*- coding: utf-8 -*-
"""QDQ INT8 量化固化后的三桶模型，并产出 manifest.json（sha256 + ORT 版本要求）。

方案（design.md D8）：onnxruntime.quantization.quantize_static，
QDQ 格式（QuantFormat.QDQ），激活 uint8 / 权重 int8 per-channel——
这是 QNN HTP 推荐的量化布局。校准数据 = calib/texts/ 下 200 段
虚构中文邮件文本（先运行 calib/gen_calib.py）。

量化本身只需要 CPU，本机（win-arm64 Python）即可完成；
QNN 侧的正确性由 verify_npu.py 的门禁判定。

若量化不可用/失败：备选路径是把仓库自带的 model_int8.onnx 走
export_fixed_shapes.py --src model_int8.onnx --suffix _int8 固化三桶；
或在 Windows x64 Python 环境复跑本脚本（见 README）。

用法：
    uv run python quantize_qdq.py
    uv run python quantize_qdq.py --seq 512          # 只量化某个桶
"""

import argparse
import hashlib
import json
import sys
from pathlib import Path

import numpy as np
import onnx
import onnxruntime as ort
from onnxruntime.quantization import (CalibrationDataReader, CalibrationMethod,
                                      QuantFormat, QuantType, quantize_static)
from tokenizers import Tokenizer

sys.stdout.reconfigure(encoding="utf-8", errors="replace")

ROOT = Path(__file__).resolve().parent
MODELS_DIR = ROOT / "models" / "openmed-qwenmed"
CALIB_DIR = ROOT / "calib" / "texts"
BUCKETS = [128, 256, 512]
MAX_CALIB_SAMPLES = 200


class TokenizedCalibReader(CalibrationDataReader):
    """把校准文本分词成 input_ids/attention_mask 供 quantize_static 消费。"""

    def __init__(self, tokenizer: Tokenizer, texts: list[str], seq_len: int,
                 extra_inputs: list[str] | None = None):
        self._tokenizer = tokenizer
        self._seq_len = seq_len
        # BERT 类模型还有 token_type_ids 等输入；除 input_ids/attention_mask
        # 外一律喂全 0 int64。
        self._extra_inputs = extra_inputs or []
        self._samples = [self._featurize(t) for t in texts]
        self._iter = iter(self._samples)

    def _featurize(self, text: str) -> dict[str, np.ndarray]:
        enc = self._tokenizer.encode(text)
        ids = enc.ids[: self._seq_len]
        mask = [1] * len(ids)
        pad = self._seq_len - len(ids)
        if pad > 0:
            ids = ids + [0] * pad
            mask = mask + [0] * pad
        out = {
            "input_ids": np.array([ids], dtype=np.int64),
            "attention_mask": np.array([mask], dtype=np.int64),
        }
        for name in self._extra_inputs:
            out[name] = np.zeros((1, self._seq_len), dtype=np.int64)
        return out

    def get_next(self) -> dict[str, np.ndarray] | None:
        return next(self._iter, None)

    def rewind(self) -> None:
        self._iter = iter(self._samples)


def sha256_of(path: Path) -> str:
    h = hashlib.sha256()
    with path.open("rb") as f:
        for chunk in iter(lambda: f.read(1 << 20), b""):
            h.update(chunk)
    return h.hexdigest()


def quantize_bucket(src: Path, dest: Path, reader: TokenizedCalibReader,
                    calibrate_method: CalibrationMethod,
                    extra_options: dict | None = None) -> dict:
    quantize_static(
        model_input=src,
        model_output=dest,
        calibration_data_reader=reader,
        quant_format=QuantFormat.QDQ,          # QNN HTP 要求 QDQ 布局
        calibrate_method=calibrate_method,
        activation_type=QuantType.QUInt8,      # QNN 推荐：激活 uint8
        weight_type=QuantType.QInt8,           # 权重 int8
        per_channel=True,
        extra_options=extra_options or {},
        # 只量化 MatMul/Gemm：Where/Equal 等 bool 输出被插 Q/DQ 会导致
        # QNN graphAddNode 6007 失败；矩阵乘占绝对耗时，收益最大。
        op_types_to_quantize=["MatMul", "Gemm"],
        use_external_data_format=True,         # 600M 模型超 protobuf 2GB 上限
    )
    return {"file": dest.name, "seq_len": int(src.stem.split("_")[-1]),
            "sha256": sha256_of(dest), "bytes": dest.stat().st_size}


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--models-dir", type=Path, default=MODELS_DIR)
    parser.add_argument("--seq", type=int, default=None, choices=BUCKETS,
                        help="只量化指定桶（默认全部）")
    parser.add_argument("--max-samples", type=int, default=MAX_CALIB_SAMPLES,
                        help="校准样本上限（默认 200；X Elite ARM64 CPU 上"
                             "每段约 15s，全量校准每桶 ~50min，调试期可调小）")
    parser.add_argument("--calibrate-method", default="MinMax",
                        choices=[m.name for m in CalibrationMethod],
                        help="MinMax 对激活分布的离群值敏感，600M 模型实测会把"
                             "输出打成近均匀低置信——优先试 Percentile/Entropy")
    parser.add_argument("--suffix", default="_int8",
                        help="输出文件名后缀（默认 _int8；对比实验可用 _int8p）")
    args = parser.parse_args()

    tok_path = args.models_dir / "tokenizer.json"
    if not tok_path.exists():
        print(f"[错误] 缺少 {tok_path}，请先运行 export_fixed_shapes.py")
        return 1
    texts = sorted(CALIB_DIR.glob("calib_*.txt"))
    if not texts:
        print(f"[错误] 缺少校准文本 {CALIB_DIR}/calib_*.txt，先运行 calib/gen_calib.py")
        return 1
    texts = [p.read_text(encoding="utf-8") for p in texts][:args.max_samples]
    tokenizer = Tokenizer.from_file(str(tok_path))
    tokenizer.enable_truncation(max(BUCKETS))

    buckets = [args.seq] if args.seq else BUCKETS
    manifest_files = []
    failures = []
    for seq_len in buckets:
        src = args.models_dir / f"model_{seq_len}.onnx"
        dest = args.models_dir / f"model_{seq_len}{args.suffix}.onnx"
        if not src.exists():
            failures.append(f"缺 {src.name}")
            continue
        print(f"[量化] {src.name} -> {dest.name}（校准样本 {len(texts)} 段，"
              f"{args.calibrate_method}）")
        try:
            input_names = [i.name for i in onnx.load(str(src)).graph.input]
            extra = [n for n in input_names
                     if n not in ("input_ids", "attention_mask")]
            reader = TokenizedCalibReader(tokenizer, texts, seq_len, extra)
            manifest_files.append(quantize_bucket(
                src, dest, reader,
                CalibrationMethod[args.calibrate_method]))
            print(f"       [OK] {manifest_files[-1]['bytes'] / 1e6:.1f} MB")
        except Exception as e:  # noqa: BLE001 - 记录阻塞原因
            failures.append(f"model_{seq_len}.onnx 量化失败: {e!r}")
            print(f"       [FAIL] {e!r}")

    # manifest：服务启动校验哈希与 ORT 版本（design.md D8）。
    # 汇总目录下所有 int8 桶（兼容分批 --seq 运行）+ fp32 桶/分词器/标签。
    seen = {f["file"] for f in manifest_files}
    for p in sorted(args.models_dir.glob(f"model_*{args.suffix}.onnx")):
        if p.name not in seen:
            manifest_files.append({"file": p.name,
                                   "seq_len": int(p.stem.split("_")[1]),
                                   "sha256": sha256_of(p),
                                   "bytes": p.stat().st_size})
    for name in ["model_128.onnx", "model_256.onnx", "model_512.onnx",
                 "tokenizer.json", "labels.json"]:
        p = args.models_dir / name
        if p.exists():
            manifest_files.append({"file": name, "sha256": sha256_of(p),
                                   "bytes": p.stat().st_size, "quantized": False})
    manifest = {
        "model": "openmed-qwenmed",
        "quant_format": "QDQ",
        "activation_type": "uint8",
        "weight_type": "int8",
        "per_channel": True,
        "required_ort_version": ort.__version__,
        "ep": "QNNExecutionProvider(backend_path=QnnHtp.dll)",
        "files": manifest_files,
    }
    # 注意：deid-server 启动校验用的是 gen_server_manifest.py 产出的
    # manifest.json（name→sha256 映射）。本文件写流水线细节，不要覆盖它。
    manifest_path = args.models_dir / "manifest.pipeline.json"
    manifest_path.write_text(
        json.dumps(manifest, ensure_ascii=False, indent=2), encoding="utf-8")
    print(f"[完成] manifest -> {manifest_path}")

    if failures:
        print("[失败项]")
        for f in failures:
            print("  -", f)
        print("[备选] uv run python export_fixed_shapes.py "
              "--src models_cache/openmed-qwenmed/model_int8.onnx --suffix _int8")
        return 2
    return 0


if __name__ == "__main__":
    raise SystemExit(main())

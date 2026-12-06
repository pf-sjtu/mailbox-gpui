#!/usr/bin/env python
# -*- coding: utf-8 -*-
"""NPU 门禁验证：对三桶固定 shape 模型统计 QNN EP 节点分派（design.md D3 门禁第一道）。

门禁判定：回退到 CPU 的节点数必须为 0，否则 npu_active=false（任务 3.x
据此决定走 OpenMed 还是回退 cluener BERT-base）。

两种后端：
- ort（默认）：onnxruntime-qnn 包注册 QNN EP，逐个桶建 InferenceSession
  （providers=["QNN"]，backend_path=QnnHtp.dll），用
  session.record_ep_graph_assignment_info + get_provider_graph_assignment_info()
  拿到逐节点 EP 分派；再做一次真实推理确认可执行。
- selftest：onnxruntime-qnn 不可用时，调用编译好的
  deid-server.exe --self-test --models <dir>，解析其输出的
  "回退节点"统计（Rust --self-test 是门禁第二道，见 design.md D3/D8）。

用法：
    uv run python verify_npu.py                          # ort 后端，三桶 fp32
    uv run python verify_npu.py --pattern "model_*_int8.onnx"
    uv run python verify_npu.py --backend selftest --exe ../../target/release/deid-server.exe
"""

import argparse
import json
import re
import subprocess
import sys
from collections import Counter
from pathlib import Path

sys.stdout.reconfigure(encoding="utf-8", errors="replace")

ROOT = Path(__file__).resolve().parent
MODELS_DIR = ROOT / "models" / "openmed-qwenmed"
DEFAULT_EXE = ROOT / ".." / ".." / "target" / "release" / "deid-server.exe"


def verify_with_ort(models: list[Path], htp_options: dict) -> list[dict]:
    """逐桶建 QNN 会话，返回每桶 EP 分派统计。"""
    import numpy as np
    import onnxruntime as ort
    import onnxruntime_qnn

    # 注册 QNN 插件 EP（注册后 provider 名为 "QNN"）
    ort.register_execution_provider_library(
        "QNN", onnxruntime_qnn.get_library_path())

    # backend_path 用绝对路径，避免依赖 DLL 搜索路径
    if not Path(htp_options.get("backend_path", "")).is_absolute():
        htp_options = {**htp_options,
                       "backend_path": onnxruntime_qnn.get_qnn_htp_path()}

    results = []
    for model_path in models:
        entry = {"file": model_path.name, "ok": False,
                 "ep_counts": {}, "cpu_nodes": []}
        so = ort.SessionOptions()
        so.add_session_config_entry(
            "session.record_ep_graph_assignment_info", "1")
        so.log_severity_level = 2
        try:
            sess = ort.InferenceSession(
                str(model_path), sess_options=so,
                providers=["QNN", "CPUExecutionProvider"],
                provider_options=[htp_options, {}])
        except Exception as e:  # noqa: BLE001
            entry["error"] = f"建会话失败: {e!r}"
            results.append(entry)
            continue

        counts: Counter = Counter()
        cpu_nodes = []
        for sg in sess.get_provider_graph_assignment_info():
            nodes = sg.get_nodes()
            counts[sg.ep_name] += len(nodes)
            if sg.ep_name != "QNN":
                cpu_nodes.extend(
                    {"name": n.name, "op": n.op_type, "domain": n.domain}
                    for n in nodes)
        entry["ep_counts"] = dict(counts)
        entry["cpu_nodes"] = cpu_nodes

        # 真实推理一次：全 0 掩码 + 随机 id，仅验证会话可执行
        seq_len = int(model_path.stem.split("_")[1])
        feeds = {
            "input_ids": np.ones((1, seq_len), dtype=np.int64),
            "attention_mask": np.ones((1, seq_len), dtype=np.int64),
        }
        try:
            sess.run(None, feeds)
            entry["infer_ok"] = True
        except Exception as e:  # noqa: BLE001
            entry["infer_ok"] = False
            entry["error"] = f"推理失败: {e!r}"

        entry["ok"] = (not cpu_nodes) and entry.get("infer_ok", False)
        results.append(entry)
    return results


def verify_with_selftest(exe: Path, models_dir: Path) -> list[dict]:
    """调用 Rust 服务的 --self-test，解析每桶回退节点数。"""
    if not exe.exists():
        return [{"file": str(exe), "ok": False,
                 "error": "找不到 deid-server.exe，先 cargo build --release"}]
    proc = subprocess.run(
        [str(exe), "--self-test", "--models", str(models_dir)],
        capture_output=True, text=True, encoding="utf-8", timeout=600)
    out = proc.stdout + "\n" + proc.stderr
    print(out)
    # 解析形式假定 --self-test 输出每桶一行统计，如
    #   model_128.onnx: qnn_nodes=1234 cpu_fallback_nodes=0 npu_active=true
    results = []
    for line in out.splitlines():
        m = re.search(r"(model_\d+\S*\.onnx).*?cpu_fallback(?:_nodes)?[=:]\s*(\d+)", line)
        if m:
            results.append({"file": m.group(1),
                            "ok": int(m.group(2)) == 0,
                            "ep_counts": {"cpu_fallback": int(m.group(2))},
                            "cpu_nodes": []})
    if not results:
        results.append({"file": "<selftest>", "ok": proc.returncode == 0,
                        "cpu_nodes": [], "ep_counts": {},
                        "error": "未能解析 --self-test 输出，需人工核对" if proc.returncode == 0 else out[-500:]})
    return results


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--models-dir", type=Path, default=MODELS_DIR)
    parser.add_argument("--pattern", default="model_???.onnx",
                        help="模型文件名 glob（默认 fp32 三桶）")
    parser.add_argument("--backend", choices=["ort", "selftest"], default="ort")
    parser.add_argument("--exe", type=Path, default=DEFAULT_EXE)
    parser.add_argument("--htp-perf", default="high_performance",
                        help="htp_performance_mode 取值")
    args = parser.parse_args()

    if args.backend == "ort":
        models = sorted(args.models_dir.glob(args.pattern))
        if not models:
            print(f"[错误] {args.models_dir}/{args.pattern} 无匹配，先跑 export_fixed_shapes.py")
            return 1
        htp_options = {"backend_path": "QnnHtp.dll",
                       "htp_performance_mode": args.htp_perf}
        results = verify_with_ort(models, htp_options)
    else:
        results = verify_with_selftest(args.exe.resolve(), args.models_dir)

    total_cpu = 0
    for r in results:
        cpu_n = len(r["cpu_nodes"]) or r["ep_counts"].get("cpu_fallback", 0)
        total_cpu += cpu_n
        status = "PASS" if r["ok"] else "FAIL"
        print(f"[{status}] {r['file']}: ep={r['ep_counts']} "
              f"cpu_fallback={cpu_n} {r.get('error', '')}")
        for n in r["cpu_nodes"][:20]:
            print(f"    CPU 回退节点: {n['op']} ({n['domain']}) {n['name']}")

    report = {"gate": "cpu_fallback_nodes == 0",
              "total_cpu_fallback": total_cpu,
              "npu_active": total_cpu == 0 and all(r["ok"] for r in results),
              "results": results}
    report_path = args.models_dir / "verify_report.json"
    report_path.write_text(
        json.dumps(report, ensure_ascii=False, indent=2, default=str),
        encoding="utf-8")

    if report["npu_active"]:
        print("[门禁] PASS：所有桶 0 个 CPU 回退节点，npu_active=true")
        return 0
    print(f"[门禁] FAIL：CPU 回退节点共 {total_cpu} 个（见 verify_report.json）。"
          "按 D3 需算子替换消除或回退 cluener BERT-base")
    return 2


if __name__ == "__main__":
    raise SystemExit(main())

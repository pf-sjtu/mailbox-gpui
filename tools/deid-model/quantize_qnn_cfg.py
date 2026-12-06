#!/usr/bin/env python
# -*- coding: utf-8 -*-
"""用 onnxruntime 官方 get_qnn_qdq_config 量化三桶模型（QNN EP 推荐配置）。

与 quantize_qdq.py 的差异：不直接调 quantize_static，而是先经
get_qnn_qdq_config 生成带 tensor-level overrides 的 StaticQuantConfig
（对 LayerNorm/Softmax 等敏感张量做定点覆盖），再交给
onnxruntime.quantization.quantize 执行。

用法：
    uv run python quantize_qnn_cfg.py --seq 128 --suffix _int8q
"""
import argparse
import sys
from pathlib import Path

from onnxruntime.quantization import quantize
from onnxruntime.quantization.execution_providers.qnn import get_qnn_qdq_config

sys.stdout.reconfigure(encoding="utf-8", errors="replace")

ROOT = Path(__file__).resolve().parent
MODELS_DIR = ROOT / "models" / "openmed-qwenmed"


def main() -> int:
    from quantize_qdq import TokenizedCalibReader, CALIB_DIR, BUCKETS, MAX_CALIB_SAMPLES
    from tokenizers import Tokenizer

    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--models-dir", type=Path, default=MODELS_DIR)
    parser.add_argument("--seq", type=int, default=None, choices=BUCKETS)
    parser.add_argument("--suffix", default="_int8q")
    parser.add_argument("--max-samples", type=int, default=MAX_CALIB_SAMPLES)
    args = parser.parse_args()

    texts = sorted(CALIB_DIR.glob("calib_*.txt"))
    if not texts:
        print(f"[错误] 缺校准文本 {CALIB_DIR}")
        return 1
    texts = [p.read_text(encoding="utf-8") for p in texts][: args.max_samples]
    tokenizer = Tokenizer.from_file(str(args.models_dir / "tokenizer.json"))
    tokenizer.enable_truncation(max(BUCKETS))

    for seq_len in ([args.seq] if args.seq else BUCKETS):
        src = args.models_dir / f"model_{seq_len}.onnx"
        dest = args.models_dir / f"model_{seq_len}{args.suffix}.onnx"
        if not src.exists():
            print(f"[缺] {src.name}")
            continue
        print(f"[量化] {src.name} -> {dest.name}（get_qnn_qdq_config）")
        reader = TokenizedCalibReader(tokenizer, texts, seq_len)
        cfg = get_qnn_qdq_config(
            model_input=src,
            calibration_data_reader=reader,
            op_types_to_quantize=["MatMul", "Gemm"],
            per_channel=True,
        )
        reader.rewind()
        quantize(src, dest, cfg)
        print(f"       [OK] {dest.stat().st_size / 1e6:.1f} MB")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())

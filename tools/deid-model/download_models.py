#!/usr/bin/env python
# -*- coding: utf-8 -*-
"""下载脱敏 NER 候选模型到 tools/deid-model/models_cache/。

候选（对应 design.md D3 有序回退）：
1. 首选 OpenMed-PII-Chinese-QwenMed-XLarge-600M-v1-onnx-android
   —— HF 上现成 ONNX（fp32/fp16/int8、opset 18、dynamic axes、token classification）。
2. 备用 uer/roberta-base-finetuned-cluener2020-chinese
   —— 官方仓库无 ONNX，仅下载 tokenizer/config 备用；若真走到回退，
      ONNX 导出需在 Windows x64 + torch 环境另行完成（见 README 阻塞说明）。

用法：
    uv run python download_models.py            # 全部下载
    uv run python download_models.py --only openmed
    uv run python download_models.py --only cluener --with-weights
"""

import argparse
import sys
from pathlib import Path

from huggingface_hub import hf_hub_download

sys.stdout.reconfigure(encoding="utf-8", errors="replace")

ROOT = Path(__file__).resolve().parent
CACHE = ROOT / "models_cache"

# 首选模型：OpenMed 现成 ONNX 仓库
OPENMED_REPO = "OpenMed/OpenMed-PII-Chinese-QwenMed-XLarge-600M-v1-onnx-android"
OPENMED_DIR = CACHE / "openmed-qwenmed"
OPENMED_FILES = [
    "model.onnx",            # fp32（外部数据在 model.onnx.data）
    "model.onnx.data",
    "model_int8.onnx",       # 官方 int8，QDQ 量化失败时的备选输入
    "config.json",
    "id2label.json",
    "openmed-onnx.json",     # 输出偏移/标签说明
    "tokenizer.json",        # tokenizers crate 直接加载
    "tokenizer_config.json",
]

# 备用模型：cluener2020 中文 BERT-base NER（无官方 ONNX）
CLUENER_REPO = "uer/roberta-base-finetuned-cluener2020-chinese"
CLUENER_DIR = CACHE / "cluener-roberta"
CLUENER_FILES = [
    "config.json",
    "vocab.txt",
    "tokenizer_config.json",
    "special_tokens_map.json",
]
CLUENER_WEIGHTS = ["pytorch_model.bin"]  # --with-weights 时才拉（~400MB）


def download(repo: str, files: list[str], dest: Path) -> list[Path]:
    """逐文件下载到 dest，返回落盘路径列表。"""
    dest.mkdir(parents=True, exist_ok=True)
    out = []
    for name in files:
        print(f"[下载] {repo}/{name}")
        path = hf_hub_download(repo_id=repo, filename=name, local_dir=dest)
        out.append(Path(path))
        print(f"       -> {path}")
    return out


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--only", choices=["openmed", "cluener"], default=None,
        help="只下载某一个候选（默认两者都下）",
    )
    parser.add_argument(
        "--with-weights", action="store_true",
        help="cluener 额外下载 pytorch_model.bin（回退导出 ONNX 时需要）",
    )
    args = parser.parse_args()

    if args.only in (None, "openmed"):
        download(OPENMED_REPO, OPENMED_FILES, OPENMED_DIR)
    if args.only in (None, "cluener"):
        files = CLUENER_FILES + (CLUENER_WEIGHTS if args.with_weights else [])
        download(CLUENER_REPO, files, CLUENER_DIR)

    print("[完成] 模型缓存目录:", CACHE)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())

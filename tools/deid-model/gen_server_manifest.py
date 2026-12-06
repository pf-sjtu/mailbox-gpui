#!/usr/bin/env python
# -*- coding: utf-8 -*-
"""生成 deid-server 启动校验用的 manifest.json（schema: files = 名称→sha256）。

覆盖目录下全部运行时资产：fp32/int8 桶 onnx、外部数据（.data/.onnx.data）、
tokenizer.json、labels.json。服务只校验列出的文件——发布 int8-only 包时
先删掉 fp32 文件再运行本脚本，manifest 就只含实际分发的文件。

用法：
    uv run python gen_server_manifest.py                       # 默认模型目录
    uv run python gen_server_manifest.py --models-dir <path>
"""
import argparse
import hashlib
import json
import re
import sys
from pathlib import Path

sys.stdout.reconfigure(encoding="utf-8", errors="replace")

ROOT = Path(__file__).resolve().parent
MODELS_DIR = ROOT / "models" / "openmed-qwenmed"


def sha256_of(path: Path) -> str:
    h = hashlib.sha256()
    with path.open("rb") as f:
        for chunk in iter(lambda: f.read(1 << 20), b""):
            h.update(chunk)
    return h.hexdigest()


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--models-dir", type=Path, default=MODELS_DIR)
    parser.add_argument("--model-version", default="openmed-pii-chinese-qwenmed-600m")
    args = parser.parse_args()

    d = args.models_dir
    # 模型 onnx + 其外部数据文件（onnx proto 内引用，两者都必须校验）
    names: list[str] = []
    for p in sorted(d.glob("model_*.onnx")):
        names.append(p.name)
        for suffix in (".data", ".onnx.data"):
            data = d / f"{p.name.replace('.onnx', '')}{suffix}"
            if data.exists():
                names.append(data.name)
    for extra in ("tokenizer.json", "labels.json"):
        if (d / extra).exists():
            names.append(extra)
    names = sorted(set(names))
    if not any(re.fullmatch(r"model_\d+(_int8)?\.onnx", n) for n in names):
        print(f"[错误] {d} 下没有 model_<bucket>[_int8].onnx")
        return 1

    manifest = {
        "model": d.name,
        "model_version": args.model_version,
        "files": {n: sha256_of(d / n) for n in names},
    }
    out = d / "manifest.json"
    out.write_text(json.dumps(manifest, ensure_ascii=False, indent=2), encoding="utf-8")
    print(f"[完成] {out}（{len(names)} 个文件）")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())

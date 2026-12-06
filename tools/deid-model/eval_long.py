#!/usr/bin/env python
# -*- coding: utf-8 -*-
"""长文本脱敏质量评测：验证「只加载最小桶」是否损失召回。

背景：`eval_samples.jsonl` 的 100 条样本长度 46–106 字符，**全部落在 128 桶**，
无法区分单桶与三桶。本脚本把样本拼成整封长邮件（数百至数千字符），
偏移按拼接位置重算，实体金标准不变，从而覆盖：

- 单 128 桶的 126-token 硬切分与 32-token 重叠跨片合并；
- 长机构名 / 长地址被片边界切断时的召回损失；
- 端到端延迟（片数变多是否反而更快）。

用法：
    python eval_long.py --gen                       # 生成 eval_long.jsonl
    python eval_long.py --base-url http://127.0.0.1:18765 --token <t>

退出码：0 = 全部门禁通过。
"""
from __future__ import annotations

import argparse
import json
import statistics
import sys
import time
import urllib.request
from collections import defaultdict
from pathlib import Path

sys.stdout.reconfigure(encoding="utf-8", errors="replace")

HERE = Path(__file__).resolve().parent
SAMPLES = HERE / "eval_samples.jsonl"
LONG_SET = HERE / "eval_long.jsonl"

# 每封长邮件拼接多少条原样本（15 条 ≈ 1000+ 字符 ≈ 单桶 9 片）。
PER_MAIL = 15
N_MAILS = 20

# 门禁：与 eval_run.py 对齐（实体级宽松召回，PERSON/ADDRESS/ORG ≥0.85）。
NER_GATE_KINDS = ("PERSON", "ADDRESS", "ORG")
NER_GATE = 0.85
# 长文本专属门禁：整体宏召回不得低于本阈值（单桶 vs 三桶对照的判据）。
MACRO_GATE = 0.85


def gen_long_set() -> None:
    """把 eval_samples.jsonl 拼成长邮件，偏移按拼接位置重算。"""
    samples = [
        json.loads(line)
        for line in SAMPLES.read_text(encoding="utf-8").splitlines()
        if line.strip()
    ]
    mails: list[dict] = []
    for m in range(N_MAILS):
        picks = [samples[(m * PER_MAIL + i) % len(samples)] for i in range(PER_MAIL)]
        parts, entities, cursor = [], [], 0
        for s in picks:
            body = s["text"]
            sep = "\n"
            parts.append(body)
            parts.append(sep)
            cursor += len(body) + len(sep)
            for ent in s["entities"]:
                entities.append({
                    "start": ent["start"] + (cursor - len(sep) - len(body)),
                    "end": ent["end"] + (cursor - len(sep) - len(body)),
                    "kind": ent["kind"],
                    "text": ent["text"],
                })
        text = "".join(parts)
        entities.sort(key=lambda e: e["start"])
        mails.append({"text": text, "entities": entities})
    LONG_SET.write_text(
        "\n".join(json.dumps(m, ensure_ascii=False) for m in mails) + "\n",
        encoding="utf-8",
    )
    lens = [len(m["text"]) for m in mails]
    print(f"已生成 {len(mails)} 封长文本 → {LONG_SET.name}；"
          f"字符长度 min={min(lens)} p50={int(statistics.median(lens))} max={max(lens)}；"
          f"实体总数={sum(len(m['entities']) for m in mails)}")


def detect(base: str, token: str | None, text: str, timeout: float) -> tuple[list[dict], float]:
    req = urllib.request.Request(
        f"{base}/v1/detect",
        data=json.dumps({"text": text}).encode(),
        headers={"Content-Type": "application/json",
                 **({"Authorization": f"Bearer {token}"} if token else {})},
        method="POST",
    )
    t0 = time.perf_counter()
    with urllib.request.urlopen(req, timeout=timeout) as resp:
        payload = json.loads(resp.read().decode())
    return payload["entities"], (time.perf_counter() - t0) * 1000.0


def overlap(a0: int, a1: int, b0: int, b1: int) -> int:
    return max(0, min(a1, b1) - max(a0, b0))


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument("--gen", action="store_true", help="只生成长文本评测集")
    ap.add_argument("--base-url", default="http://127.0.0.1:18765")
    ap.add_argument("--token", default=None)
    ap.add_argument("--timeout", type=float, default=120.0)
    args = ap.parse_args()

    if args.gen or not LONG_SET.exists():
        gen_long_set()
    if args.gen:
        return 0

    mails = [json.loads(l) for l in LONG_SET.read_text(encoding="utf-8").splitlines() if l.strip()]
    total: dict[str, int] = defaultdict(int)
    hit_loose: dict[str, int] = defaultdict(int)
    hit_exact: dict[str, int] = defaultdict(int)
    misses: list[dict] = []
    latencies: list[float] = []

    for i, m in enumerate(mails):
        try:
            preds, ms = detect(args.base_url, args.token, m["text"], args.timeout)
        except Exception as e:  # noqa: BLE001
            print(f"[{i}] detect 失败: {e}")
            for ent in m["entities"]:
                total[ent["kind"]] += 1
            continue
        latencies.append(ms)
        for ent in m["entities"]:
            k = ent["kind"]
            total[k] += 1
            same = [p for p in preds if p["kind"] == k]
            if any(p["start"] == ent["start"] and p["end"] == ent["end"] for p in same):
                hit_exact[k] += 1
                hit_loose[k] += 1
            elif any(overlap(p["start"], p["end"], ent["start"], ent["end"]) for p in same):
                hit_loose[k] += 1
            else:
                misses.append({"mail": i, "kind": k, "text": ent["text"],
                               "span": [ent["start"], ent["end"]],
                               "preds": [(p["kind"], p["start"], p["end"],
                                          round(p.get("score", 0), 3)) for p in preds]})

    print(f"{'kind':12s} {'n':>4s} {'loose':>6s} {'exact':>6s}")
    macro_loose, macro_exact, n_kind = 0.0, 0.0, 0
    for k in sorted(total):
        n = total[k]
        macro_loose += hit_loose[k] / n
        macro_exact += hit_exact[k] / n
        n_kind += 1
        print(f"{k:12s} {n:4d} {hit_loose[k]/n:6.2f} {hit_exact[k]/n:6.2f}")
    macro_loose /= max(n_kind, 1)
    macro_exact /= max(n_kind, 1)
    print(f"macro loose recall = {macro_loose:.3f}; macro exact = {macro_exact:.3f}")

    if latencies:
        latencies.sort()
        p50 = statistics.median(latencies)
        p95 = latencies[min(len(latencies) - 1, int(len(latencies) * 0.95))]
        print(f"端到端延迟 n={len(latencies)} p50={p50:.0f}ms "
              f"p95={p95:.0f}ms max={latencies[-1]:.0f}ms")

    print(f"漏检 {len(misses)} 条（前 10 条明细）:")
    for m in misses[:10]:
        print("  -", json.dumps(m, ensure_ascii=False)[:200])

    ner_ok = all(hit_loose[k] / total[k] >= NER_GATE for k in NER_GATE_KINDS if total[k])
    print(f"NER 门禁(≥{NER_GATE})={'PASS' if ner_ok else 'FAIL'}; "
          f"macro 门禁(≥{MACRO_GATE})={'PASS' if macro_loose >= MACRO_GATE else 'FAIL'}")
    return 0 if (ner_ok and macro_loose >= MACRO_GATE) else 1


if __name__ == "__main__":
    raise SystemExit(main())

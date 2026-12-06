#!/usr/bin/env python
# -*- coding: utf-8 -*-
"""质量抽检（openspec ai-deid-gateway 任务 3.6）。

对 eval_samples.jsonl 逐条 POST /v1/detect，按 kind 统计实体级 recall：
命中 = 预测实体 kind 相同且字符 span 与标注 span 有重叠（IoU>0，宽松口径；
严格精确匹配单列报告）。

用法：
    uv run python eval_run.py --base-url http://127.0.0.1:8765 --token-env MAILBOX_DEID_TOKEN
"""
import argparse
import json
import sys
import urllib.request
from collections import defaultdict
from pathlib import Path

sys.stdout.reconfigure(encoding="utf-8", errors="replace")

SAMPLES = Path(__file__).resolve().parent / "eval_samples.jsonl"


def detect(base: str, token: str | None, text: str, timeout: float) -> list[dict]:
    req = urllib.request.Request(
        f"{base}/v1/detect",
        data=json.dumps({"text": text}).encode(),
        headers={"Content-Type": "application/json",
                 **({"Authorization": f"Bearer {token}"} if token else {})},
        method="POST",
    )
    with urllib.request.urlopen(req, timeout=timeout) as resp:
        return json.loads(resp.read().decode())["entities"]


def overlap(a0: int, a1: int, b0: int, b1: int) -> int:
    return max(0, min(a1, b1) - max(a0, b0))


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument("--base-url", default="http://127.0.0.1:8765")
    ap.add_argument("--token-env", default="MAILBOX_DEID_TOKEN")
    ap.add_argument("--timeout", type=float, default=30.0)
    args = ap.parse_args()
    import os
    token = os.environ.get(args.token_env)

    samples = [json.loads(l) for l in
               SAMPLES.read_text(encoding="utf-8").splitlines() if l.strip()]
    total = defaultdict(int)
    hit_loose = defaultdict(int)   # 同 kind 且 span 有重叠
    hit_exact = defaultdict(int)   # 同 kind 且 span 完全一致
    misses: list[dict] = []
    for i, s in enumerate(samples):
        try:
            preds = detect(args.base_url, token, s["text"], args.timeout)
        except Exception as e:  # noqa: BLE001
            print(f"[{i}] detect 失败: {e}")
            for ent in s["entities"]:
                total[ent["kind"]] += 1
            continue
        for ent in s["entities"]:
            k = ent["kind"]
            total[k] += 1
            same = [p for p in preds if p["kind"] == k]
            if any(p["start"] == ent["start"] and p["end"] == ent["end"]
                   for p in same):
                hit_exact[k] += 1
                hit_loose[k] += 1
            elif any(overlap(p["start"], p["end"], ent["start"], ent["end"])
                     for p in same):
                hit_loose[k] += 1
            else:
                misses.append({"i": i, "kind": k, "text": ent["text"],
                               "preds": [(p["kind"], p["start"], p["end"],
                                          round(p.get("score", 0), 3))
                                         for p in preds]})

    print(f"{'kind':12s} {'n':>3s} {'loose':>6s} {'exact':>6s}")
    macro_loose, macro_n = 0.0, 0
    for k in sorted(total):
        n = total[k]
        macro_loose += hit_loose[k] / n
        macro_n += 1
        print(f"{k:12s} {n:3d} {hit_loose[k]/n:6.2f} {hit_exact[k]/n:6.2f}")
    print(f"macro loose recall = {macro_loose / max(macro_n, 1):.3f}")
    print(f"漏检 {len(misses)} 条（前 15 条明细）:")
    for m in misses[:15]:
        print("  -", json.dumps(m, ensure_ascii=False)[:220])
    # 门禁：PERSON/ADDRESS/ORG loose recall ≥0.85，规则类(手机/证件/卡/邮箱/URL) =1.0
    ner_ok = all(hit_loose[k] / total[k] >= 0.85
                 for k in ("PERSON", "ADDRESS", "ORG") if total[k])
    rule_kinds = ("PHONE", "ID_CARD", "BANK_CARD", "EMAIL", "URL")
    rule_ok = all(hit_loose[k] == total[k] for k in rule_kinds if total[k])
    print(f"NER 门禁(≥0.85)={'PASS' if ner_ok else 'FAIL'}; "
          f"规则门禁(=1.0)={'PASS' if rule_ok else 'FAIL'}")
    return 0 if ner_ok and rule_ok else 1


if __name__ == "__main__":
    raise SystemExit(main())

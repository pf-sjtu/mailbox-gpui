#!/usr/bin/env python
# -*- coding: utf-8 -*-
"""生成 100 条带字符级标注的评测样本 eval_samples.jsonl。

格式：{"text": ..., "entities": [{"start": int, "end": int, "kind": str, "text": str}]}
偏移由生成器按拼接时的实际位置计算（Python str 下标即 Unicode 标量偏移），
不做任何事后人工标注。覆盖 PERSON/ADDRESS/ORG/PHONE/ID_CARD/BANK_CARD/EMAIL/URL。

用法：uv run python gen_eval.py
"""

import json
import sys
from pathlib import Path

sys.stdout.reconfigure(encoding="utf-8", errors="replace")

# 复用校准集的虚构数据工厂（同一包内直接导入）
from calib.gen_calib import (make_addr, make_bankcard, make_email, make_idcard,
                             make_person, make_phone, make_url, ORGS, SEED)
import random

OUT = Path(__file__).resolve().parent / "eval_samples.jsonl"
N_SAMPLES = 100

# 模板：普通片段用 {}，实体位用 [KIND]；生成时按序填充
TEMPLATES = [
    "您好 [PERSON]，您的快递已到 [ADDRESS]，联系电话 [PHONE]。",
    "兹证明 [PERSON] 身份证号 [ID_CARD] 系 [ORG] 员工。",
    "请将款项汇入 [PERSON] 银行卡 [BANK_CARD]，发票抬头 [ORG]。",
    "订单收件人 [PERSON]，地址 [ADDRESS]，电话 [PHONE]，物流 [URL]。",
    "会议联系人 [PERSON]（[ORG]），邮箱 [EMAIL]，电话 [PHONE]。",
    "账户 [EMAIL] 异地登录，请访问 [URL] 或致电 [PHONE]。",
    "尊敬的客户 [PERSON]，您在 [ORG] 的预约地址为 [ADDRESS]，请携带身份证 [ID_CARD]。",
    "[ORG] 通知：请 [PERSON] 于本周内回复 [EMAIL]，详情见 [URL]。",
    "报销单：开户人 [PERSON]，卡号 [BANK_CARD]，单位 [ORG]，邮寄 [ADDRESS]。",
    "客服回执：工单归属 [ORG]，处理人 [PERSON]，联系 [EMAIL] / [PHONE]。",
    "温馨提醒 [PERSON]，请核对收货地址 [ADDRESS] 与备用邮箱 [EMAIL]。",
    "关于续保：被保人 [PERSON]，证件号 [ID_CARD]，扣款卡 [BANK_CARD]，保单 [URL]。",
]


def gen_sample(rng: random.Random) -> dict:
    """按模板拼装文本，并在填充实体时记录实际字符偏移。"""
    template = rng.choice(TEMPLATES)
    person = make_person(rng)  # 同人一致：模板内多个 [PERSON] 位用不同人更真实，按位独立生成
    factories = {
        "PERSON": lambda: make_person(rng),
        "ADDRESS": lambda: make_addr(rng),
        "ORG": lambda: rng.choice(ORGS),
        "PHONE": lambda: make_phone(rng),
        "ID_CARD": lambda: make_idcard(rng),
        "BANK_CARD": lambda: make_bankcard(rng),
        "EMAIL": lambda: make_email(rng, person),
        "URL": lambda: make_url(rng),
    }

    text_parts, entities, cursor = [], [], 0
    pos = 0
    while True:
        l = template.find("[", pos)
        if l < 0:
            seg = template[pos:]
            text_parts.append(seg)
            cursor += len(seg)
            break
        r = template.find("]", l)
        head = template[pos:l]
        text_parts.append(head)
        cursor += len(head)
        kind = template[l + 1:r]
        value = factories[kind]()
        entities.append({"start": cursor, "end": cursor + len(value),
                         "kind": kind, "text": value})
        text_parts.append(value)
        cursor += len(value)
        pos = r + 1
    return {"text": "".join(text_parts), "entities": entities}


def main() -> int:
    rng = random.Random(SEED + 7)
    kinds_covered = set()
    with OUT.open("w", encoding="utf-8") as f:
        for _ in range(N_SAMPLES):
            sample = gen_sample(rng)
            for e in sample["entities"]:
                kinds_covered.add(e["kind"])
                # 自检：偏移必须能切回原文片段
                assert sample["text"][e["start"]:e["end"]] == e["text"]
            f.write(json.dumps(sample, ensure_ascii=False) + "\n")
    print(f"[完成] {N_SAMPLES} 条 -> {OUT}，覆盖类别: {sorted(kinds_covered)}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())

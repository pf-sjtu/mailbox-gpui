#!/usr/bin/env python
# -*- coding: utf-8 -*-
"""长实体压力评测：单 128 桶 vs 三桶在「无标点超长实体」上的召回差异。

eval_long.py 的长邮件由 15 条短样本拼接，实体长度 ≤20 字，落在单片内，
测不出片边界切断风险。本脚本构造真实邮件里最难的情形：

- 40–70 字无标点长机构名（发票抬头、合同甲方）；
- 30–50 字连写长地址；
- 名单式连续人名；
- 中英文数字混排长 token 串。

同一批样本分别打给 buckets=[128] 与 buckets=[128,256,512] 的两个实例，
比较逐类召回；判定标准：单桶 recall ≥ 三桶 − 1 个百分点。
"""
from __future__ import annotations

import json
import statistics
import sys
import time
import urllib.request
from collections import defaultdict
from pathlib import Path

sys.stdout.reconfigure(encoding="utf-8", errors="replace")

OUT = Path(__file__).resolve().parent / "stress_samples.jsonl"

# 虚构长实体素材（无标点，强迫模型靠上下文切分）
ORGS_LONG = [
    "深圳市南山区粤海街道大冲社区联合高新技术创业服务中心第三分中心对外合作与产业孵化管理部",
    "北京中关村科技园区海淀园管理委员会创新创业服务处产学研合作与科技成果转化办公室",
    "上海浦东新区张江高科技园区集成电路设计孵化基地运营管理有限公司综合服务部",
    "中国电子科技集团公司第五十四研究所微波与卫星通信研究中心总体论证室",
]
ADDR_LONG = [
    "广东省深圳市福田区华强北街道深南中路航天科技广场B座二十七层零五零七室",
    "上海市浦东新区张江路号创新苑十二号楼三层东侧A区第三会议室",
    "北京市海淀区中关村大街一号生命科学园六号楼二层东门收发室代收点",
    "杭州市西湖区文三路九号东部软件园创新大厦A座一千零八号工位",
]
PERSON_RUNS = [
    ["王梓涵", "李思远", "陈欣怡", "刘博文", "赵雨欣"],
    ["欧阳明轩", "司马相如", "诸葛云帆", "上官婉儿", "司徒静怡"],
]
MIXED = [
    "订单SN20240613-88421937-QQ7721450891的收货人姓名拼音缩写为LZXQ",
    "发票代码011002200311、号码38472651，抬头深圳市远望信息技术有限公司",
]


def build() -> list[dict]:
    """构造压力样本，返回 [{'text', 'entities'}]，偏移由拼接位置计算。"""
    samples: list[dict] = []

    def add(text: str, ents: list[tuple[int, int, str]]) -> None:
        samples.append({
            "text": text,
            "entities": [{"start": s, "end": e, "kind": k, "text": text[s:e]} for s, e, k in ents],
        })

    # 1) 长机构名：前后各加正常句子，模拟合同/发票正文
    for org in ORGS_LONG:
        prefix = "兹有我单位作为本项目甲方，与乙方签订技术服务采购合同，现将相关开票信息通知如下。"
        suffix = "以上信息如有疑问请于五个工作日内联系项目经理，逾期视为确认。"
        text = prefix + org + suffix
        add(text, [(len(prefix), len(prefix) + len(org), "ORG")])

    # 2) 长地址：连写、无空格
    for addr in ADDR_LONG:
        prefix = "请将合同原件寄送至以下地址收件，并由前台代为转交相关责任人签收确认后回邮。"
        suffix = "收件人电话见短信通知，寄出后请自行保留快递单号以便后续查询。"
        text = prefix + addr + suffix
        add(text, [(len(prefix), len(prefix) + len(addr), "ADDRESS")])

    # 3) 名单式连续人名（人名之间只有顿号/空格，不构成句末切分）
    for names in PERSON_RUNS:
        prefix = "本次项目评审会参会人员名单如下，请各位准时出席并携带本人证件原件进行身份核验登记。"
        joined = "、".join(names)
        suffix = "以上人员信息由人力资源部统一维护，如需变更请于会议前三个工作日提交申请。"
        text = prefix + joined + suffix
        ents = []
        cursor = len(prefix)
        for n in names:
            ents.append((cursor, cursor + len(n), "PERSON"))
            cursor += len(n) + 1  # + 顿号
        add(text, ents)

    # 4) 中英数字混排：长 token 串里的中文实体
    for mixed in MIXED:
        text = "根据物流系统回传的单据校验结果，" + mixed + "，如信息不符请于二十四小时内联系客服处理。"
        # 标注该串内的中文机构名/短串
        import re
        for m in re.finditer(r"[一-鿿]{4,}", mixed):
            add(text, [(len("根据物流系统回传的单据校验结果，") + m.start(),
                        len("根据物流系统回传的单据校验结果，") + m.end(), "ORG")])

    OUT.write_text("\n".join(json.dumps(s, ensure_ascii=False) for s in samples) + "\n",
                   encoding="utf-8")
    lens = [len(s["text"]) for s in samples]
    ents = sum(len(s["entities"]) for s in samples)
    ent_lens = [e["end"] - e["start"] for s in samples for e in s["entities"]]
    print(f"已生成 {len(samples)} 条压力样本 → {OUT.name}")
    print(f"文本长度 min={min(lens)} max={max(lens)}；实体数={ents}；"
          f"实体长度 min={min(ent_lens)} max={max(ent_lens)} p50={int(statistics.median(ent_lens))}")
    return samples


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


def score(base: str, token: str | None, samples: list[dict], timeout: float) -> dict:
    total: dict[str, int] = defaultdict(int)
    hit: dict[str, int] = defaultdict(int)
    exact: dict[str, int] = defaultdict(int)
    detail: list[dict] = []
    lat: list[float] = []
    for i, s in enumerate(samples):
        try:
            preds, ms = detect(base, token, s["text"], timeout)
        except Exception as e:  # noqa: BLE001
            print(f"  [{i}] detect 失败: {e}")
            continue
        lat.append(ms)
        for ent in s["entities"]:
            k = ent["kind"]
            total[k] += 1
            same = [p for p in preds if p["kind"] == k]
            if any(p["start"] == ent["start"] and p["end"] == ent["end"] for p in same):
                exact[k] += 1
                hit[k] += 1
            elif any(overlap(p["start"], p["end"], ent["start"], ent["end"]) for p in same):
                hit[k] += 1
                detail.append({"i": i, "kind": k, "gold": ent["text"],
                               "gold_span": [ent["start"], ent["end"]],
                               "pred": [[p["start"], p["end"], round(p.get("score", 0), 2)]
                                        for p in same]})
    lat.sort()
    return {"total": dict(total), "hit": dict(hit), "exact": dict(exact),
            "detail": detail, "lat": lat,
            "p50": statistics.median(lat) if lat else 0.0,
            "p95": lat[min(len(lat) - 1, int(len(lat) * 0.95))] if lat else 0.0}


def main() -> int:
    import argparse
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument("--gen", action="store_true")
    ap.add_argument("--single-url", default="http://127.0.0.1:18802")
    ap.add_argument("--multi-url", default="http://127.0.0.1:18801")
    ap.add_argument("--token", default="probe-token-ab")
    ap.add_argument("--timeout", type=float, default=120.0)
    args = ap.parse_args()

    samples = build() if (args.gen or not OUT.exists()) else [
        json.loads(l) for l in OUT.read_text(encoding="utf-8").splitlines() if l.strip()
    ]
    if args.gen:
        return 0

    results = {}
    for name, base in (("single_128", args.single_url), ("three_buckets", args.multi_url)):
        print(f"--- {name} @ {base} ---")
        r = score(base, args.token, samples, args.timeout)
        results[name] = r
        for k in sorted(r["total"]):
            n = r["total"][k]
            print(f"  {k:8s} n={n:3d} loose={r['hit'][k]/n:.3f} exact={r['exact'][k]/n:.3f}")
        print(f"  延迟 p50={r['p50']:.0f}ms p95={r['p95']:.0f}ms")

    s, m = results["single_128"], results["three_buckets"]
    print("\n=== 判定：单 128 桶 vs 三桶（逐类宽松召回差）===")
    ok = True
    for k in sorted(m["total"]):
        a = s["hit"].get(k, 0) / m["total"][k]
        b = m["hit"][k] / m["total"][k]
        delta = a - b
        flag = "OK" if delta >= -0.01 else "REGRESSION"
        if delta < -0.01:
            ok = False
        print(f"  {k:8s} single={a:.3f} multi={b:.3f} delta={delta:+.3f} {flag}")
    if s["detail"]:
        print(f"\nsingle_128 部分命中明细（前 5）:")
        for d in s["detail"][:5]:
            print("  -", json.dumps(d, ensure_ascii=False)[:200])
    print(f"\n结论：{'单桶可用（无显著召回损失）' if ok else '单桶出现召回回退，不可用'}")
    return 0 if ok else 1


if __name__ == "__main__":
    raise SystemExit(main())

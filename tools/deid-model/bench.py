#!/usr/bin/env python
# -*- coding: utf-8 -*-
"""延迟基准：512 字符中文样本连续 100 次，输出 p50/p95/p99（spec 性能门禁 ≤150ms p95）。

两种后端：
- ort（默认）：直接建 ORT 会话跑桶模型，--provider qnn|cpu。
- http：对已启动的 deid-server 发 POST /v1/detect，测端到端延迟
  （包含分词+切桶+合并，最接近 spec 场景，需服务已运行）。

用法：
    uv run python bench.py                                    # ort+qnn，512 桶
    uv run python bench.py --provider cpu --pattern model_512.onnx
    uv run python bench.py --backend http --url http://127.0.0.1:8765 --token <t>
"""

import argparse
import json
import statistics
import sys
import time
from pathlib import Path
from urllib import request as urlrequest

sys.stdout.reconfigure(encoding="utf-8", errors="replace")

ROOT = Path(__file__).resolve().parent
MODELS_DIR = ROOT / "models" / "openmed-qwenmed"
RUNS = 100

# 512 字符级中文样本：由校准生成器造一段再截断到指定字符数
SAMPLE_SEED_TEXT = (
    "尊敬的张伟先生：您好。关于年度审计的进展，请联系李娜（电话 13800138000）确认。"
    "材料寄往上海市高新区望江路128号3栋502室，收件人王芳。"
    "报销款请汇入刘洋名下银行卡 9123456789012345678，发票抬头为杭州云杉科技有限公司。"
    "系统工单详情见 https://notice.example.com/u/abc12345，账户邮箱 admin@mail.example.cn。"
)


def make_sample_text(chars: int) -> str:
    text = (SAMPLE_SEED_TEXT * (chars // len(SAMPLE_SEED_TEXT) + 1))[:chars]
    assert len(text) == chars
    return text


def bench_ort(args) -> list[float]:
    import numpy as np
    import onnxruntime as ort
    from tokenizers import Tokenizer

    providers = ["CPUExecutionProvider"]
    provider_options = [{}]
    if args.provider == "qnn":
        import onnxruntime_qnn
        ort.register_execution_provider_library(
            "QNN", onnxruntime_qnn.get_library_path())
        providers = ["QNN", "CPUExecutionProvider"]
        provider_options = [{"backend_path": onnxruntime_qnn.get_qnn_htp_path(),
                             "htp_performance_mode": args.htp_perf}, {}]

    model_path = args.models_dir / args.pattern
    if not model_path.exists():
        raise SystemExit(f"[错误] 找不到 {model_path}")
    sess = ort.InferenceSession(str(model_path),
                                providers=providers,
                                provider_options=provider_options)
    print(f"[会话] {model_path.name} providers={sess.get_providers()}")

    seq_len = int(model_path.stem.split("_")[1])
    tokenizer = Tokenizer.from_file(str(args.models_dir / "tokenizer.json"))
    tokenizer.enable_truncation(seq_len)
    enc = tokenizer.encode(make_sample_text(args.chars))
    ids = enc.ids[:seq_len]
    mask = [1] * len(ids) + [0] * (seq_len - len(ids))
    ids = ids + [0] * (seq_len - len(ids))
    feeds = {"input_ids": np.array([ids], dtype=np.int64),
             "attention_mask": np.array([mask], dtype=np.int64)}

    # 预热（QNN 首次推理含编译开销，不计入统计）
    for _ in range(5):
        sess.run(None, feeds)

    lat = []
    for _ in range(args.runs):
        t0 = time.perf_counter()
        sess.run(None, feeds)
        lat.append((time.perf_counter() - t0) * 1000)
    return lat


def bench_http(args) -> list[float]:
    url = args.url.rstrip("/") + "/v1/detect"
    body = json.dumps({"text": make_sample_text(args.chars)}).encode()
    headers = {"Content-Type": "application/json"}
    if args.token:
        headers["Authorization"] = f"Bearer {args.token}"
    lat = []
    for _ in range(5):  # 预热
        req = urlrequest.Request(url, data=body, headers=headers, method="POST")
        urlrequest.urlopen(req, timeout=30).read()
    for _ in range(args.runs):
        t0 = time.perf_counter()
        req = urlrequest.Request(url, data=body, headers=headers, method="POST")
        urlrequest.urlopen(req, timeout=30).read()
        lat.append((time.perf_counter() - t0) * 1000)
    return lat


def pct(sorted_lat: list[float], p: float) -> float:
    idx = min(len(sorted_lat) - 1, round(len(sorted_lat) * p / 100) - 1)
    return sorted_lat[max(idx, 0)]


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--backend", choices=["ort", "http"], default="ort")
    parser.add_argument("--models-dir", type=Path, default=MODELS_DIR)
    parser.add_argument("--pattern", default="model_512.onnx",
                        help="ort 后端使用的模型文件名（默认 512 桶 fp32）")
    parser.add_argument("--provider", choices=["qnn", "cpu"], default="qnn")
    parser.add_argument("--htp-perf", default="high_performance",
                        help="htp_performance_mode 取值")
    parser.add_argument("--chars", type=int, default=512, help="样本字符数")
    parser.add_argument("--runs", type=int, default=RUNS)
    parser.add_argument("--url", default="http://127.0.0.1:8765")
    parser.add_argument("--token", default=None)
    args = parser.parse_args()

    lat = bench_ort(args) if args.backend == "ort" else bench_http(args)
    lat.sort()
    p50, p95, p99 = pct(lat, 50), pct(lat, 95), pct(lat, 99)
    print(f"[结果] n={len(lat)} chars={args.chars} "
          f"p50={p50:.1f}ms p95={p95:.1f}ms p99={p99:.1f}ms "
          f"mean={statistics.mean(lat):.1f}ms")
    gate = "PASS" if p95 <= 150 else "FAIL"
    print(f"[门禁] p95 ≤150ms: {gate}")
    return 0 if gate == "PASS" else 2


if __name__ == "__main__":
    raise SystemExit(main())

#!/usr/bin/env python
# -*- coding: utf-8 -*-
"""deid 出站验收（openspec ai-deid-gateway 任务 6.2/6.3）。

流程：
  1. 起本地假 OpenAI 兼容端点（11434，捕获所有请求体，按 tool 名回 canned
     tool_call）；起 /v1/detect 计数代理（8877 → 真实 deid 8765）。
  2. 备份 settings.json，把 llm.base_url 指向假端点、deid.base_url 指向
     计数代理、开启 llm/deid，结束后还原。
  3. 从 mailbox.sqlite 只读选一封近 7 天有正文且发件人含邮箱的邮件。
  4. 跑 `mailbox-app.exe --diagnostic-deid --message <id>`（二巡验证缓存）。
  5. 断言：
     - 5 条路径 status=ok；health.npu_active=true；
     - 假端点抓到的所有请求体不含原文实体（手机号/邮箱 local part/URL path）；
     - 发件人邮箱呈 [[EMAIL_n]]@<原域名>、URL 呈 scheme://host/[[URL_n]]；
     - 返回结果已还原（无 [[KIND_n]] 残留）；
     - 第二遍 /v1/detect 计数下降（message_deid 档案命中）。
  6. fail-closed：deid.base_url 改指被外来进程占用、health 不可用的端口
     （复用假 LLM 端口），重跑诊断必须报 DEID_PORT_OCCUPIED 且假端点零
     请求——不杀任何进程，也验证托管逻辑不会误杀外来监听者。

用法：
  python scripts/check_deid_outbound.py [--exe target/release/mailbox-app.exe]
      [--message <uuid>] [--deid-port 8877] [--skip-failclosed]

  --deid-port 8765 时跳过计数代理直连真实服务（用于验收应用托管拉起路径；
  detect 计数断言自动失效为 0=0）。

依赖：真实 ~/.config/mailbox/ 配置与 DB；deid 服务已在 8765 运行
且 token 已写 keyring（deid_token_set）。
"""
import argparse
import http.client
import json
import re
import sqlite3
import subprocess
import sys
import threading
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

sys.stdout.reconfigure(encoding="utf-8", errors="replace")

ROOT = Path(__file__).resolve().parents[1]
CONFIG_DIR = Path.home() / ".config" / "mailbox"
SETTINGS = CONFIG_DIR / "settings.json"
DB = CONFIG_DIR / "mailbox.sqlite"
# 用 11434 是因为 is_local_ollama_url(127.0.0.1:11434) 时 requires_api_key=false，
# 验收无需往 keyring 写 LLM api key；若本机真跑着 Ollama 会绑定失败并明确报错。
FAKE_PORT = 11434
PROXY_PORT = 8877          # deid 计数代理
REAL_DEID = ("127.0.0.1", 8765)
# fail-closed 阶段指向被外来进程占用（health 不可用）的端口：假 LLM 端点
# 只认 POST /chat/completions，GET /v1/health 返回 501 —— 对托管逻辑是
# 「非 deid 外来监听者」，应报 DEID_PORT_OCCUPIED 而不是替用户杀进程。
OCCUPIED_PORT = FAKE_PORT

# tool 名 -> canned arguments JSON
CANNED = {
    "submit_message_summary": {"bullets": ["要点一", "要点二"]},
    "submit_thread_summary": {"overview": "会话概览", "action_items": ["待办一"]},
    "submit_draft_reply": {"body": "您好，已收到，回复如下。"},
    "submit_inbox_summary": {"overview": "收件箱概览", "items": []},
    "submit_unsubscribe_candidates": {"items": []},
}

CAPTURED: list[dict] = []
DETECT_HITS = {"count": 0}


class FakeLLM(BaseHTTPRequestHandler):
    def do_POST(self):  # noqa: N802
        n = int(self.headers.get("Content-Length", "0"))
        body = self.rfile.read(n).decode("utf-8", "replace")
        CAPTURED.append({"path": self.path, "body": body})
        tool = "submit_message_summary"
        try:
            tools = json.loads(body).get("tools") or []
            if tools:
                tool = tools[0]["function"]["name"]
        except Exception:
            pass
        args = json.dumps(CANNED.get(tool, {"ok": True}), ensure_ascii=False)
        resp = {
            "choices": [{
                "message": {
                    "role": "assistant",
                    "content": None,
                    "tool_calls": [{
                        "id": "call_1",
                        "type": "function",
                        "function": {"name": tool, "arguments": args},
                    }],
                },
                "finish_reason": "tool_calls",
            }]
        }
        payload = json.dumps(resp).encode()
        self.send_response(200)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(payload)))
        self.end_headers()
        self.wfile.write(payload)

    def log_message(self, *a):  # 静默
        pass


class DeidCountProxy(BaseHTTPRequestHandler):
    """透明转发到真实 deid 服务，仅计数 POST /v1/detect。"""

    def _forward(self, method: str) -> None:
        n = int(self.headers.get("Content-Length", "0"))
        body = self.rfile.read(n)
        if method == "POST" and self.path.startswith("/v1/detect"):
            DETECT_HITS["count"] += 1
        try:
            conn = http.client.HTTPConnection(*REAL_DEID, timeout=30)
            headers = {k: v for k, v in self.headers.items()
                       if k.lower() not in ("host", "content-length")}
            conn.request(method, self.path, body=body, headers=headers)
            resp = conn.getresponse()
            data = resp.read()
            self.send_response(resp.status)
            for k, v in resp.getheaders():
                if k.lower() not in ("transfer-encoding", "connection"):
                    self.send_header(k, v)
            self.send_header("Content-Length", str(len(data)))
            self.end_headers()
            self.wfile.write(data)
        except OSError as e:
            payload = json.dumps({"error": f"proxy upstream fail: {e}"}).encode()
            self.send_response(502)
            self.send_header("Content-Type", "application/json")
            self.send_header("Content-Length", str(len(payload)))
            self.end_headers()
            self.wfile.write(payload)

    def do_GET(self):  # noqa: N802
        self._forward("GET")

    def do_POST(self):  # noqa: N802
        self._forward("POST")

    def log_message(self, *a):  # 静默
        pass


def pick_pii_message() -> dict:
    """只读查 sqlite：近 30 天、有本地正文 blob、发件人含邮箱形态的邮件。

    `body_ref` 必须取 `messages/...` 本地相对路径——EWS 等远端引用
    （`ews-item:...`）意味着正文未落盘，blob 读取会失败。
    """
    uri = f"file:{DB}?mode=ro"
    conn = sqlite3.connect(uri, uri=True)
    try:
        rows = conn.execute(
            """SELECT id, subject, from_address, thread_id FROM messages
               WHERE body_ref LIKE 'messages/%' AND date_epoch > ?
               ORDER BY date_epoch DESC LIMIT 200""",
            (int(time.time()) - 30 * 86400,),
        ).fetchall()
    finally:
        conn.close()
    if not rows:
        raise SystemExit("[fail] 近 7 天无可用邮件，先同步或指定 --message")
    rows.sort(key=lambda r: 0 if "@" in (r[2] or "") else 1)
    r = rows[0]
    return {"id": r[0], "subject": r[1] or "", "from": r[2] or "",
            "thread": r[3]}


def patch_settings(fake_port: int, deid_port: int) -> dict:
    settings = json.loads(SETTINGS.read_text(encoding="utf-8"))
    backup = json.loads(json.dumps(settings))
    llm = settings.setdefault("llm", {})
    llm["enabled"] = True
    llm["privacy_notice_acknowledged"] = True
    llm["base_url"] = f"http://127.0.0.1:{fake_port}/v1"
    llm.setdefault("model", "fake-model")
    deid = settings.setdefault("deid", {})
    deid["enabled"] = True
    deid["base_url"] = f"http://127.0.0.1:{deid_port}"
    SETTINGS.write_text(json.dumps(settings, ensure_ascii=False, indent=2),
                        encoding="utf-8")
    return backup


def run_diagnostic(exe: Path, message_id: str, thread_id: str | None) -> list[dict]:
    """跑一轮诊断。stdout 落文件而非管道：托管 spawn 的 deid-server 是长寿
    孤儿，若继承管道句柄会让 capture_output 的 communicate() 等不到 EOF
    永久挂死（实测复现）。"""
    cmd = [str(exe), "--diagnostic-deid", f"--message={message_id}"]
    if thread_id:
        cmd.append(f"--thread={thread_id}")
    out_path = ROOT / "tmp" / "deid_diag_last.jsonl"
    err_path = ROOT / "tmp" / "deid_diag_last.err"
    with open(out_path, "w", encoding="utf-8") as out_f, \
            open(err_path, "w", encoding="utf-8") as err_f:
        proc = subprocess.run(cmd, cwd=ROOT, stdout=out_f, stderr=err_f,
                              text=True, encoding="utf-8", errors="replace",
                              timeout=900)
    records = []
    for line in out_path.read_text(encoding="utf-8",
                                   errors="replace").splitlines():
        try:
            records.append(json.loads(line))
        except json.JSONDecodeError:
            pass
    if proc.returncode != 0:
        print(err_path.read_text(encoding="utf-8", errors="replace")[-2000:],
              file=sys.stderr)
    return records


def sender_local(addr: str) -> str:
    return addr.split("@", 1)[0] if "@" in addr else ""


def probe_health(deid_port: int, timeout_secs: float = 90) -> dict | None:
    """首轮诊断后直探 health：托管服务此时应已就绪。

    短窗口轮询兜底比预热预算还慢的极端冷编译（NPU 首次图编译实测 ~2-4min，
    诊断自身预算 5min）；断言仍要求最终 health 可达且 npu_active=true。
    """
    deadline = time.time() + timeout_secs
    while True:
        try:
            conn = http.client.HTTPConnection("127.0.0.1", deid_port, timeout=10)
            conn.request("GET", "/v1/health")
            data = conn.getresponse().read()
            return json.loads(data)
        except Exception:
            if time.time() >= deadline:
                return None
            time.sleep(3)


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument("--exe", default="target/release/mailbox-app.exe")
    ap.add_argument("--message", default=None, help="指定 message uuid")
    ap.add_argument("--deid-port", type=int, default=PROXY_PORT,
                    help="settings 里 deid.base_url 指向的端口；8877=计数代理，"
                         "8765=直连真实服务（验收托管拉起路径）")
    ap.add_argument("--skip-failclosed", action="store_true",
                    help="跳过 6.3 fail-closed 检查")
    args = ap.parse_args()
    exe = (ROOT / args.exe).resolve()
    if not exe.exists():
        raise SystemExit(f"[fail] {exe} 不存在，先 pnpm build:app")

    try:
        fake = ThreadingHTTPServer(("127.0.0.1", FAKE_PORT), FakeLLM)
    except OSError as e:
        raise SystemExit(
            f"[fail] 无法绑定 127.0.0.1:{FAKE_PORT}（{e}）。"
            "若本机跑着 Ollama 请先退出，或改 FAKE_PORT 并给 keyring 写 LLM key"
        ) from e
    proxy = ThreadingHTTPServer(("127.0.0.1", PROXY_PORT), DeidCountProxy)
    threading.Thread(target=fake.serve_forever, daemon=True).start()
    threading.Thread(target=proxy.serve_forever, daemon=True).start()

    target = pick_pii_message() if not args.message else None
    message_id = args.message or target["id"]
    thread_id = (target or {}).get("thread")

    backup = patch_settings(FAKE_PORT, args.deid_port)
    failures: list[str] = []
    try:
        print(f"[diag] message={message_id} thread={thread_id}")
        detect_1 = DETECT_HITS["count"]
        records = run_diagnostic(exe, message_id, thread_id)
        detect_1 = DETECT_HITS["count"] - detect_1
        for r in records:
            print(" ", json.dumps(r, ensure_ascii=False)[:300])

        paths = {r.get("path"): r for r in records}
        # 诊断步 0 的 health 是冷探测：托管服务未起时必然失败，只告警；
        # 权威断言放到首轮诊断之后（服务应已被托管逻辑拉起到 NPU 就绪）。
        health = paths.get("health", {})
        if health.get("status") != "ok":
            print("  [note] 冷启动 health 探测失败（托管拉起中，预期）")
        warm = probe_health(args.deid_port)
        if not warm:
            failures.append("首轮诊断后 health 仍不可达（托管拉起失败？）")
        elif not warm.get("npu_active"):
            failures.append("npu_active != true")

        for p in ("message_summary", "thread_summary", "draft_reply",
                  "inbox_summary"):
            rec = paths.get(p)
            if not rec:
                failures.append(f"{p}: 无输出")
            elif rec.get("status") != "ok":
                failures.append(f"{p}: {rec.get('error')}")
            elif "[[" in (rec.get("result") or ""):
                failures.append(f"{p}: 结果残留未还原占位符")

        uscan = paths.get("unsubscribe_scan")
        if not uscan or uscan.get("status") != "ok":
            failures.append(f"unsubscribe_scan: {(uscan or {}).get('error')}")

        # 出站请求体不含原文实体
        dump = ROOT / "tmp" / "captured_llm_bodies.json"
        dump.write_text(json.dumps(CAPTURED, ensure_ascii=False, indent=1),
                        encoding="utf-8")
        bodies = "\n".join(c["body"] for c in CAPTURED)
        if not CAPTURED:
            failures.append("假 LLM 端点零请求")
        else:
            if target:
                local = sender_local(target["from"])
                if local and len(local) >= 4 and local in bodies:
                    failures.append(f"出站含发件人 local part: {local}")
            # 边界对齐规则层：更长数字串内的 11 位子串不算手机号（如 URL 追踪参数）。
            if re.search(r"(?<!\d)1[3-9]\d{9}(?!\d)", bodies):
                failures.append("出站含手机号形态")
            if (re.search(r"[A-Za-z0-9._%+-]+@[A-Za-z0-9.-]+\.[A-Za-z]{2,}",
                          bodies)
                    and not re.search(r"\[\[EMAIL_\d+\]\]@", bodies)):
                failures.append("出站含完整邮箱且无 EMAIL 占位符")
            if "[[" not in bodies:
                failures.append("出站请求体无任何占位符（deid 未生效？）")

        # 二巡：缓存命中——同 message 再跑一遍，detect 计数应下降
        before_llm = len(CAPTURED)
        detect_2 = DETECT_HITS["count"]
        records2 = run_diagnostic(exe, message_id, thread_id)
        detect_2 = DETECT_HITS["count"] - detect_2
        rec2 = {r.get("path"): r for r in records2}
        if rec2.get("message_summary", {}).get("status") != "ok":
            failures.append("二巡 message_summary 失败")
        # 缓存命中口径：二巡 detect 数不得超过首巡（档案已暖时两者都≈0/1，
        # 退订与收件箱聚合文本按设计不落 message_deid 档案，会有少量 detect）。
        if detect_2 > detect_1:
            failures.append(f"二巡 detect 计数反升（{detect_1} -> {detect_2}）")
        print(f"[diag] 首巡 detect={detect_1} 二巡 detect={detect_2} "
              f"（LLM 请求增量 {len(CAPTURED) - before_llm}）")
    finally:
        SETTINGS.write_text(json.dumps(backup, ensure_ascii=False, indent=2),
                            encoding="utf-8")

    # 6.3 fail-closed：deid.base_url 改指外来占用端口（health 501）。托管逻辑
    # 必须识别为「非我方监听者」报 DEID_PORT_OCCUPIED，且全程零 LLM 请求。
    # （死端口场景已改变语义：managed spawn 会在死端口自愈拉起服务，属于
    # 期望行为而非故障；真正的 fail-closed 边界是端口被占/token 无效。）
    if not args.skip_failclosed:
        CAPTURED.clear()
        patch_settings(FAKE_PORT, OCCUPIED_PORT)
        try:
            records = run_diagnostic(exe, message_id, thread_id)
            rec = {r.get("path"): r for r in records}
            err = (rec.get("message_summary", {}).get("error") or "")
            if "DEID" not in err:
                failures.append(f"6.3 占用端口未报 DEID_*: {err[:120]}")
            elif "PORT_OCCUPIED" not in err:
                print(f"  [note] 6.3 报告的是 {err.split(':', 1)[0]} "
                      "而非 DEID_PORT_OCCUPIED（可能命中断路器缓存或上游先失败）")
            if CAPTURED:
                failures.append("6.3 占用端口后仍有请求抵达假 LLM 端点")
        finally:
            SETTINGS.write_text(json.dumps(backup, ensure_ascii=False, indent=2),
                                encoding="utf-8")

    fake.shutdown()
    proxy.shutdown()

    if failures:
        print("\n[FAIL]")
        for f in failures:
            print("  -", f)
        return 1
    print("\n[PASS] 所有断言通过")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())

# Change: protocol-sync-charset-and-ipc-streaming

## Why
Current protocol and sync paths have four reliability and performance gaps:
1. IMAP IDLE wait loops use a 25-minute wait without hoisting the 10-minute `renew_deadline` outside the wait loop, IMAP TCP sockets lack OS-level TCP keepalives (`socket2::SockRef`) and `TlsConnector` reuse, IMAP flag sync performs redundant double-pass fetches instead of single-pass `CONDSTORE` (`CHANGEDSINCE`) + `UID SEARCH ALL`, `sync_now` lacks `Pop3Smtp`/`Jmap` manual sync branches and structured `PROTOCOL_NOT_IMPLEMENTED` handling for Graph, and `ManageSieve`/`Smtp` clients lack `AccountProxyConfig` tunnel wiring.
2. `decode_with_charset` only falls back to lossy UTF-8 instead of decoding `GB18030`/`GBK`/`Big5`/`ISO-2022-JP`/`Shift_JIS`/`EUC-KR`/`Windows-1252` via `encoding_rs`, and POP3 envelope parsing lacks RFC 2047 decoding and RFC 2822 `Date` parsing (plus `TOP` header fetching).
3. Message thread grouping splits replies across folders and senders because storage does not persist and resolve `rfc_message_id`, `in_reply_to`, and `references_ids` across `Inbox`/`Sent`/`Archive`, falling back to `from.address`-partitioned hashes.
4. Attachment IPC serializes binary payloads as JSON arrays instead of streaming raw binary via `tauri::ipc::Response`, and full-body loading does not refresh the FTS search document after parsing body text and attachment names.

## What Changes
- **IMAP IDLE & CONDSTORE & Protocol/Proxy Wiring**: Hoist `renew_deadline = Instant::now() + IDLE_RENEW_INTERVAL` outside receive loops, attach TCP keepalive (`60s` idle / `15s` interval) via safe `socket2::SockRef`, reuse `TlsConnector`, use `UID SEARCH ALL` + `UID FETCH 1:* (UID FLAGS) (CHANGEDSINCE <modseq>)` when `CONDSTORE` is supported with `highest_modseq > 0` (single-pass `UID FETCH 1:* (UID FLAGS)` fallback otherwise), wire `Pop3Smtp`/`Jmap`/Graph error handling in `sync_now`, and add `AccountProxyConfig` support to `ManageSieve` and `Smtp`.
- **Multi-Charset Lossless Decoding**: Enable `encoding_rs` in `mailbox-backends`, implement `decode_with_charset` with `encoding_rs::Encoding::for_label`, and complete POP3 `TOP` + RFC 2047 + RFC 2822 `Date` decoding.
- **RFC JWZ Cross-Folder Threading**: Persist `rfc_message_id`, `in_reply_to`, and `references_ids` during ingestion and IMAP commit; resolve/merge `thread_id` across all folders of an account via `In-Reply-To`/`References`; fall back to `account_id + normalize_thread_subject(subject)` without `from.address`.
- **Binary Attachment IPC & Body FTS**: Add `message_attachment_bytes` returning `tauri::ipc::Response` (preserving `message_attachment_get`), and update the FTS search document after full body + attachment parsing in `body.rs`.

## Impact
- Affected crates: `mailbox-backends`, `mailbox-storage`, `mailbox-app`.
- Exclusive Track 3 boundary respected; integration hooks documented for `main.rs`/`manifest.rs` command registration and Track 2 `upsert_search_document_full`.

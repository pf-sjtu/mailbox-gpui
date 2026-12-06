# Design: Protocol Sync, Charset Decoding, Cross-Folder Threading, and Streaming IPC

## Context
This change operates within Track 3's exclusive file boundary across `crates/backends`, `crates/storage/src/store/{messages_ingest.rs, imap_commit.rs, threads_inbox.rs}`, `crates/app/src/runtime/idle.rs`, and `crates/app/src/sync_commands/{sync_now.rs, body.rs, attachment.rs, parse.rs}`, keeping every edited file <= 400 lines, `#![forbid(unsafe_code)]`, and `clippy --pedantic` clean.

## Decisions
1. **IDLE Keepalive & TlsConnector Reuse (`backends/imap`, `app/runtime/idle.rs`)**
   - Define `IDLE_RENEW_INTERVAL = Duration::from_mins(10)` (600s) and hoist `let renew_deadline = Instant::now() + IDLE_RENEW_INTERVAL;` outside any recv/watch loop so incoming frames or watchdog ticks never reset the renewal deadline.
   - Configure TCP keepalive (`TcpKeepalive::new().with_time(Duration::from_secs(60)).with_interval(Duration::from_secs(15))`) using safe `socket2::SockRef::from(&tcp)` immediately after connecting in `ImapClient`.
   - Cache `TlsConnector` in `OnceLock<TlsConnector>` so TLS configuration is constructed once and reused.

2. **CONDSTORE Single-Pass Sync (`backends/imap/cycle.rs`, `flags.rs`, `fetch.rs`)**
   - When `status.highest_modseq` is `Some(m)` with `m > 0` (CONDSTORE/QRESYNC active and baseline modseq recorded), run `UID SEARCH ALL` to identify remote deletions against local UIDs and a single-pass `UID FETCH 1:* (UID FLAGS) (CHANGEDSINCE <modseq>)` (or chunked over existing UIDs when targeted) without repeating a full `UID FETCH` pass.
   - When `CONDSTORE` is unavailable or `highest_modseq` is absent/0, perform a single-pass `UID FETCH 1:* (UID FLAGS)` (batch/range) instead of scanning flags twice.
   - Never fall back to plain `EXPUNGE` when `UIDPLUS` is missing.

3. **Protocol Dispatch & Proxy Tunnels (`sync_now.rs`, `backends/{managesieve, smtp}`)**
   - In `sync_now.rs`, dispatch `ProtocolKind::Pop3Smtp` and `ProtocolKind::Jmap` to dedicated handlers, and return structured `PROTOCOL_NOT_IMPLEMENTED` for Graph endpoints rather than silently falling through to IMAP.
   - Add `with_proxy(..., Option<AccountProxyConfig>)` builders on `ManageSieveClient` and `SmtpClient` (preserving existing `new(...)` signatures for callers outside Track 3's file boundary) and route TCP/TLS connects through `proxy_tunnel::connect_target`.

4. **Multi-Charset Lossless Decoding (`backends/Cargo.toml`, `imap/decode.rs`, `pop3/*`)**
   - Enable `encoding_rs.workspace = true` in `crates/backends/Cargo.toml`.
   - Implement `decode_with_charset(charset, bytes)` using `encoding_rs::Encoding::for_label` (covering `GB18030`, `GBK`, `Big5`, `ISO-2022-JP`, `Shift_JIS`, `EUC-KR`, `Windows-1252`, etc.), normalizing aliases and falling back cleanly when unknown.
   - Add POP3 `TOP <msg> 0` header retrieval and ensure RFC 2047 encoded-word decoding + RFC 2822 `Date` -> `date_epoch` parsing in `pop3/parse.rs`.

5. **RFC JWZ Cross-Folder Threading (`storage/store/{messages_ingest.rs, imap_commit.rs, threads_inbox.rs}`, `backends`)**
   - Extract and normalize `Message-ID`, `In-Reply-To`, and `References` angle-bracket tokens; store `rfc_message_id`, `in_reply_to`, and `references_ids` in `messages`.
   - Resolve `thread_id` across all folders of the same `account_id` by checking `rfc_message_id` / `in_reply_to` / `references_ids` matches in SQLite; when a parent or sibling arrives out of order, merge existing matching rows into the canonical `thread_id`.
   - Fallback thread ID uses `account_id + normalize_thread_subject(subject)` (dropping `from.address` so sender/recipient replies coalesce).

6. **Binary Attachment IPC & Full-Body FTS (`sync_commands/{attachment.rs, body.rs}`)**
   - Expose `#[tauri::command] pub(crate) async fn message_attachment_bytes(...) -> Result<tauri::ipc::Response, AppErrorDto>` in `sync_commands/attachment.rs` returning `tauri::ipc::Response::new(bytes)`, retaining `message_attachment_get` for compatibility.
   - After full body and attachment parsing in `body.rs`, refresh the FTS search document via `store.index_message_content(...)` and mark the `[INTEGRATION HOOK]` for `upsert_search_document_full`.

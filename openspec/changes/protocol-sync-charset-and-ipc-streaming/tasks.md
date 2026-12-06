# Tasks

## Phase A: OpenSpec
- [x] Create `.openspec.yaml`, `proposal.md`, `design.md`, `tasks.md`, and 4 capability `spec.md` files
- [x] Validate change spec with `openspec validate protocol-sync-charset-and-ipc-streaming`

## Phase B: Implementation & Tests
- [x] 1.1 Fix IMAP IDLE `renew_deadline` hoisting outside receive loop (`IDLE_RENEW_INTERVAL` = 10 min) in `runtime/idle.rs` and `backends/src/imap`
- [x] 1.2 Add `socket2::SockRef` TCP keepalive (`60s` idle, `15s` interval) and `TlsConnector` reuse in `crates/backends/src/imap/client.rs`
- [x] 1.3 Implement CONDSTORE single-pass sync (`UID SEARCH ALL` + `UID FETCH 1:* (UID FLAGS) (CHANGEDSINCE <modseq>)`) and single-pass `UID FETCH 1:* (UID FLAGS)` fallback in `crates/backends/src/imap/cycle.rs` (no plain `EXPUNGE` fallback)
- [x] 1.4 Implement `Pop3Smtp`/`Jmap` branches and structured `PROTOCOL_NOT_IMPLEMENTED` Graph handling in `sync_now.rs`, plus `AccountProxyConfig` tunnel support in `ManageSieve` and `Smtp`
- [x] 2.1 Enable `encoding_rs` in `crates/backends/Cargo.toml` and replace `decode_with_charset` fallback with `encoding_rs::Encoding::for_label`
- [x] 2.2 Implement POP3 `TOP` retrieval, RFC 2047 encoded-word decoding, and RFC 2822 `Date` -> `date_epoch` parsing
- [x] 3.1 Parse, persist, and resolve `rfc_message_id`, `in_reply_to`, and `references_ids` for cross-folder JWZ threading in `crates/storage/src/store/{messages_ingest.rs, imap_commit.rs, threads_inbox.rs}` and `backends` (subject fallback without `from.address`)
- [x] 4.1 Add `message_attachment_bytes` returning `tauri::ipc::Response` in `sync_commands/attachment.rs` (preserving `message_attachment_get`) and update FTS index after body parse in `sync_commands/body.rs`
- [x] 5.1 Add unit/integration tests for charsets (GB18030/Shift_JIS/Big5/POP3), CONDSTORE/fallback, IDLE deadline, cross-folder `In-Reply-To` threading, and `message_attachment_bytes`
- [x] 5.2 Verify every modified file <= 400 lines, `cargo fmt --all --check`, `cargo clippy -- -D warnings`, and `cargo test`

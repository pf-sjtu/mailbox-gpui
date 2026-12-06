## ADDED Requirements

### Requirement: Raw Binary Attachment Streaming IPC Command
The application backend SHALL expose `message_attachment_bytes` returning `Result<tauri::ipc::Response, AppErrorDto>` so attachment bytes stream directly without JSON array serialization overhead, while retaining `message_attachment_get` for backward compatibility.

#### Scenario: Fetch attachment bytes via streaming IPC
- **WHEN** `message_attachment_bytes` is called with a valid `AttachmentRequest`
- **THEN** it resolves the attachment bytes and returns `tauri::ipc::Response` carrying the raw binary buffer, or returns a structured `AppErrorDto` if missing

### Requirement: Search Index Refresh on Full Body Parse
After full RFC 822 body and attachment metadata are parsed in `body.rs`, the backend SHALL update the message search index entry with subject, sender, parsed text body, and attachment filenames.

#### Scenario: Body download updates full-text search index
- **WHEN** `load_body_inner` fetches and parses a full message body and attachment list
- **THEN** it invokes the store search document upsert/index helper with the parsed body text and attachment filenames

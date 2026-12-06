## Mail Operations

### `message_list_unified_inbox`

List envelopes across all accounts' inbox folders, merged by date.

| | |
|---|---|
| **Command** | `message_list_unified_inbox` |
| **Sync/Async** | sync |
| **Parameters** | `MessageListRequestDto` |
| **Returns** | `Result<MessageEnvelopeDto[], string>` |

```typescript
interface MessageListRequestDto {
  limit: number;
  offset: number;
}

interface MessageEnvelopeDto {
  message_id: string;
  account_id: string;
  folder_id: string;
  from_display_name: string | null;
  from_address: string;
  subject: string;
  snippet: string;
  seen: boolean;
  flagged: boolean;
  pinned: boolean;
  has_attachment: boolean;
  date_epoch: number | null;  // Unix epoch seconds
}
```

```typescript
const messages = await invoke<MessageEnvelopeDto[]>("message_list_unified_inbox", {
  request: { limit: 50, offset: 0 },
});
```

---

### `message_list_folder`

List messages in a specific folder. Supports flat or conversation threading mode.

| | |
|---|---|
| **Command** | `message_list_folder` |
| **Sync/Async** | sync |
| **Parameters** | `MessageListFolderRequestDto` |
| **Returns** | `Result<MessageListItemDto[], string>` |

```typescript
interface MessageListFolderRequestDto {
  folder_id: string;
  limit: number;
  offset: number;
  mode: string;  // "flat" | "conversation"
}

// Discriminated union — "kind" tag at top level
type MessageListItemDto =
  | { kind: "message"; /* MessageEnvelopeDto fields */ }
  | { kind: "thread"; thread_id: string; account_id: string; subject: string;
      message_count: number; latest_message_id: string; latest_folder_id: string;
      latest_snippet: string; unread_count: number; has_attachment: boolean; pinned: boolean; }
```

```typescript
const items = await invoke<MessageListItemDto[]>("message_list_folder", {
  request: { folder_id: "...", limit: 50, offset: 0, mode: "flat" },
});
```

---

### `message_list_thread`

List all messages within a conversation thread.

| | |
|---|---|
| **Command** | `message_list_thread` |
| **Sync/Async** | sync |
| **Parameters** | `MessageListThreadRequestDto` |
| **Returns** | `Result<MessageEnvelopeDto[], string>` |

```typescript
interface MessageListThreadRequestDto {
  thread_id: string;
  limit: number;
  offset: number;
}
```

---

### `message_get_body`

Fetch the full body of a message. Uses local cache when available; otherwise downloads from IMAP, caches the blob, and parses MIME. Non-inline attachments are returned as base64 (up to 8 MB per attachment).

| | |
|---|---|
| **Command** | `message_get_body` |
| **Sync/Async** | async |
| **Parameters** | `MessageBodyRequestDto` |
| **Returns** | `Result<MessageBodyDto, string>` |

```typescript
interface MessageBodyRequestDto {
  message_id: string;
}

interface MessageBodyDto {
  message_id: string;
  text: string;                   // plain text body (fallback: stripped HTML)
  html: string | null;            // HTML body with inline cid images replaced by data: URIs
  downloaded: boolean;            // true if network fetch was triggered (false = cache hit)
  attachments: MailAttachmentDto[];
}

interface MailAttachmentDto {
  filename: string;
  mime_type: string;
  size: number;
  is_inline: boolean;             // true for cid-embedded images
  content_id: string | null;
  content_base64: string;         // empty for oversized inline resources
}
```

```typescript
const body = await invoke<MessageBodyDto>("message_get_body", {
  request: { message_id: "550e8400-..." },
});
```

---

### `message_update_flags`

Update message flags (read/unread, starred, pinned, labels). Only provided fields are modified; omitted fields remain unchanged.

| | |
|---|---|
| **Command** | `message_update_flags` |
| **Sync/Async** | sync |
| **Parameters** | `MessageUpdateFlagsRequestDto` |
| **Returns** | `Result<MessageOperationDto, string>` |

```typescript
interface MessageUpdateFlagsRequestDto {
  message_id: string;
  seen?: boolean;         // true = mark as read
  flagged?: boolean;      // true = star
  pinned?: boolean;
  labels?: string[];      // replaces all labels (not additive)
}

interface MessageOperationDto {
  message_id: string;
  queued_sync_operation_id: string | null;  // sync operation queued to outbox
}
```

```typescript
// Mark as read and star
const op = await invoke<MessageOperationDto>("message_update_flags", {
  request: { message_id: "...", seen: true, flagged: true },
});
```

---

### `message_move`

Move a message to a different folder.

| | |
|---|---|
| **Command** | `message_move` |
| **Sync/Async** | sync |
| **Parameters** | `MessageMoveRequestDto` |
| **Returns** | `Result<MessageOperationDto, string>` |

```typescript
interface MessageMoveRequestDto {
  message_id: string;
  target_folder_id: string;
}
```

---

### `message_copy`

Copy a message to a different folder (creates a new local message ID).

| | |
|---|---|
| **Command** | `message_copy` |
| **Sync/Async** | sync |
| **Parameters** | `MessageCopyRequestDto` |
| **Returns** | `Result<MessageOperationDto, string>` |

```typescript
interface MessageCopyRequestDto {
  message_id: string;
  target_folder_id: string;
}
```

---

### `message_batch`

Execute a batch operation on multiple messages.

| | |
|---|---|
| **Command** | `message_batch` |
| **Sync/Async** | sync |
| **Parameters** | `MessageBatchRequestDto` |
| **Returns** | `Result<MessageBatchResultDto, string>` |

```typescript
interface MessageBatchRequestDto {
  message_ids: string[];
  action: MessageBatchAction;
  batch_limit?: number;
}

type MessageBatchAction =
  | { kind: "mark_read" }
  | { kind: "mark_unread" }
  | { kind: "delete" }
  | { kind: "move"; target_folder_id: string }
  | { kind: "add_labels"; labels: string[] }
  | { kind: "mark_junk" };

interface MessageBatchResultDto {
  requested_count: number;
  attempted_count: number;
  success_count: number;
  failure_count: number;
  queued_sync_operation_ids: string[];
  failures: MessageBatchFailureDto[];
}

interface MessageBatchFailureDto {
  message_id: string;
  error: string;
}
```

```typescript
const result = await invoke<MessageBatchResultDto>("message_batch", {
  request: {
    message_ids: ["id1", "id2", "id3"],
    action: { kind: "mark_read" },
  },
});
```

---

## LLM / AI Configuration

### `llm_config_get`

Read current LLM configuration (model, tokens, temperature, API key presence).

| | |
|---|---|
| **Command** | `llm_config_get` |
| **Sync/Async** | sync |
| **Parameters** | _(none)_ |
| **Returns** | `Result<LlmConfigStatusDto, string>` |

```typescript
interface LlmConfigStatusDto {
  enabled: boolean;
  privacy_notice_acknowledged: boolean;
  base_url: string | null;
  model: string | null;
  max_tokens: number;
  temperature: string;                  // decimal string, e.g. "0.7"
  timeout_secs: number;
  summarize_max_input_chars: number;
  has_api_key: boolean;
  requires_api_key: boolean;
}
```

---

### `llm_config_set`

Update LLM configuration. Optionally test the connection inline (when `test_connection: true`). API key is stored in the system keyring, not in settings.

| | |
|---|---|
| **Command** | `llm_config_set` |
| **Sync/Async** | async |
| **Parameters** | `LlmConfigSetRequestDto` |
| **Returns** | `Result<LlmConfigStatusDto, string>` |

```typescript
interface LlmConfigSetRequestDto {
  enabled: boolean;
  base_url?: string;
  model?: string;
  max_tokens: number;
  temperature: string;
  timeout_secs: number;
  summarize_max_input_chars: number;
  api_key?: string;                    // written to keyring
  clear_api_key?: boolean;             // true to delete stored key
  test_connection?: boolean;           // if true, validates before saving
  acknowledge_privacy_notice?: boolean;
}
```

```typescript
await invoke<LlmConfigStatusDto>("llm_config_set", {
  request: {
    enabled: true,
    model: "gpt-4",
    api_key: "sk-...",
    max_tokens: 4096,
    temperature: "0.7",
    timeout_secs: 30,
    summarize_max_input_chars: 12000,
    acknowledge_privacy_notice: true,
  },
});
```

---

### `llm_config_test`

Test LLM connectivity without persisting configuration changes.

| | |
|---|---|
| **Command** | `llm_config_test` |
| **Sync/Async** | async |
| **Parameters** | `LlmConfigSetRequestDto` |
| **Returns** | `Result<LlmConfigTestDto, string>` |

```typescript
interface LlmConfigTestDto {
  ok: boolean;
  endpoint: string;
  model: string;
  message: string;  // human-readable result description
}
```

---

### `ai_summarize_message`

Queue an async job to summarize a single message using the configured LLM.

| | |
|---|---|
| **Command** | `ai_summarize_message` |
| **Sync/Async** | sync (job runs in background) |
| **Parameters** | `AiSummarizeMessageRequestDto` |
| **Returns** | `AiJobStartDto` |

```typescript
interface AiSummarizeMessageRequestDto {
  message_id: string;
}

interface AiJobStartDto {
  job_id: string;
  status: string;  // "queued"
}
```

---

### `ai_summarize_thread`

Queue an async job to summarize an entire conversation thread.

| | |
|---|---|
| **Command** | `ai_summarize_thread` |
| **Sync/Async** | sync (job runs in background) |
| **Parameters** | `AiSummarizeThreadRequestDto` |
| **Returns** | `AiJobStartDto` |

```typescript
interface AiSummarizeThreadRequestDto {
  thread_id: string;
}
```

---

### `ai_draft_reply`

Queue an async job to generate a draft reply for a message.

| | |
|---|---|
| **Command** | `ai_draft_reply` |
| **Sync/Async** | sync (job runs in background) |
| **Parameters** | `AiDraftReplyRequestDto` |
| **Returns** | `AiJobStartDto` |

```typescript
interface AiDraftReplyRequestDto {
  message_id?: string;
  thread_id?: string;
  tone?: string;
  language?: string;
  extra_instructions?: string;
}
```

---

### `ai_job_status`

Poll the status of an AI job (summarize, draft, etc.).

| | |
|---|---|
| **Command** | `ai_job_status` |
| **Sync/Async** | sync |
| **Parameters** | `AiJobRequestDto` |
| **Returns** | `Result<AiJobStatusDto, string>` |

```typescript
interface AiJobRequestDto {
  job_id: string;
}

interface AiJobStatusDto {
  job_id: string;
  status: string;     // "queued" | "running" | "completed" | "failed" | "cancelled"
  feature: string;    // "message_summary" | "thread_summary" | "draft_reply"
  result: string | null;
  error: string | null;
  truncated: boolean;
}
```

---

### `ai_cancel`

Cancel a running or queued AI job.

| | |
|---|---|
| **Command** | `ai_cancel` |
| **Sync/Async** | sync |
| **Parameters** | `AiJobRequestDto` |
| **Returns** | `Result<AiJobStatusDto, string>` |

---

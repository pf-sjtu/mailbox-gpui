## Error Format

All commands that return `Result<T, String>` use a uniform error string. The bridge manifest exposes the canonical shape:

```typescript
interface AppCommandError {
  code: string;      // e.g. "VALIDATION_ERROR", "APP_LOCK_STATE_POISONED"
  category: string;  // e.g. "validation", "state", "auth"
  message: string;   // human-readable description
  retryable: boolean;
}
```

Error codes observed in the codebase:

| Code / Pattern | Meaning |
|---|---|
| `VALIDATION_ERROR` | Input validation failed |
| `APP_LOCK_STATE_POISONED` | Internal mutex poisoned (rare, usually panic recovery) |
| `AI_JOB_STATE_POISONED` | AI job mutex poisoned |
| `AI_JOB_NOT_FOUND: {id}` | Queried AI job does not exist |
| `account not found: {id}` | Account UUID not in database |
| `missing oauth_refresh token for account {id}` | OAuth refresh token absent from keyring |
| `imap password not found for managesieve auth` | Missing IMAP credential for Sieve deployment |
| `temp mail worker not configured` | Temp-mail worker domain missing from config |
| `temp mail jwt not found for address` | Temp-address JWT absent from keyring |

---

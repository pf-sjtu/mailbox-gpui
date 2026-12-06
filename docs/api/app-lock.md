## App Lock

### `app_lock_status`

Read the current lock state including failed-attempt count and auto-lock timeout.

| | |
|---|---|
| **Command** | `app_lock_status` |
| **Sync/Async** | sync |
| **Parameters** | _(none)_ |
| **Returns** | `Result<AppLockStatusDto, string>` |

```typescript
interface AppLockStatusDto {
  enabled: boolean;
  locked: boolean;
  passphrase_configured: boolean;
  auto_lock_timeout_secs: number | null;
  failed_attempts: number;
  max_failed_attempts: number;
}
```

---

### `app_lock_set`

Enable/disable app lock, set or change passphrase, and configure auto-lock timeout and max failed attempts.

| | |
|---|---|
| **Command** | `app_lock_set` |
| **Sync/Async** | sync |
| **Parameters** | `AppLockSetRequestDto` |
| **Returns** | `Result<AppLockStatusDto, string>` |

```typescript
interface AppLockSetRequestDto {
  enabled: boolean;
  passphrase?: string;
  auto_lock_timeout_secs?: number;
  max_failed_attempts?: number;
}
```

```typescript
await invoke<AppLockStatusDto>("app_lock_set", {
  request: {
    enabled: true,
    passphrase: "my-secret",
    auto_lock_timeout_secs: 300,
    max_failed_attempts: 5,
  },
});
```

---

### `app_lock_unlock`

Attempt to unlock the app with a passphrase. Returns error if passphrase is wrong or lock is disabled.

| | |
|---|---|
| **Command** | `app_lock_unlock` |
| **Sync/Async** | sync |
| **Parameters** | `AppLockUnlockRequestDto` |
| **Returns** | `Result<AppLockStatusDto, string>` |

```typescript
interface AppLockUnlockRequestDto {
  passphrase: string;
}
```

---

### `app_lock_lock`

Force-lock the app (if enabled in config).

| | |
|---|---|
| **Command** | `app_lock_lock` |
| **Sync/Async** | sync |
| **Parameters** | _(none)_ |
| **Returns** | `Result<AppLockStatusDto, string>` |

---

### `app_lock_record_activity`

Record user activity timestamp for auto-lock idle detection.

| | |
|---|---|
| **Command** | `app_lock_record_activity` |
| **Sync/Async** | sync |
| **Parameters** | _(none)_ |
| **Returns** | `Result<AppLockStatusDto, string>` |

---

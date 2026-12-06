## Sync

### `account_sync_now`

Trigger an immediate IMAP sync for an account. Discovers folders and performs incremental envelope synchronization for each subscribed folder.

| | |
|---|---|
| **Command** | `account_sync_now` |
| **Sync/Async** | async |
| **Parameters** | `AccountSyncRequestDto` |
| **Returns** | `Result<AccountSyncReportDto, string>` |

```typescript
interface AccountSyncRequestDto {
  account_id: string;
}

interface AccountSyncReportDto {
  account_id: string;
  folders_synced: number;
  total_inserted: number;
  folders: FolderSyncReportDto[];
}

interface FolderSyncReportDto {
  folder_id: string;
  name: string;
  inserted: number;
  skipped_existing: number;
  uidvalidity_reset: boolean;
  error: string | null;
}
```

```typescript
const report = await invoke<AccountSyncReportDto>("account_sync_now", {
  request: { account_id: "550e8400-..." },
});
```

---

### `account_revalidate`

Probe IMAP connectivity without performing a full sync. Updates account status based on whether login succeeds.

| | |
|---|---|
| **Command** | `account_revalidate` |
| **Sync/Async** | async |
| **Parameters** | `AccountSyncRequestDto` |
| **Returns** | `Result<AccountRevalidateDto, string>` |

```typescript
interface AccountRevalidateDto {
  account_id: string;
  status: string;       // "active" | "needs_auth"
  imap_ok: boolean;
  error: string | null; // reason for failure; empty on success
}
```

---

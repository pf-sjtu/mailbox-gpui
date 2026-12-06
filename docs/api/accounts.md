## Account Management

### `account_list`

List all configured accounts.

| | |
|---|---|
| **Command** | `account_list` |
| **Sync/Async** | sync |
| **Parameters** | _(none)_ |
| **Returns** | `AccountDto[]` |

```typescript
interface AccountDto {
  account_id: string;
  email: string;
  display_name: string;
  protocol: string;       // e.g. "Imap", "Pop3"
  auth_type: string;      // e.g. "password", "oauth2"
  status: string;         // "active" | "needs_auth"
}
```

```typescript
const accounts = await invoke<AccountDto[]>("account_list");
```

---

### `account_prepare_add`

Create a new account with auto-resolved server configuration. Persists account, identity, and server config to the local database. Returns the resolved configuration for the frontend to display.

| | |
|---|---|
| **Command** | `account_prepare_add` |
| **Sync/Async** | async |
| **Parameters** | `AccountPrepareAddRequestDto` |
| **Returns** | `Result<AccountPrepareAddDto, string>` |

```typescript
interface AccountPrepareAddRequestDto {
  email: string;
  display_name?: string;
  auth_type?: string;             // "password" | "oauth2"
  incoming_host?: string;         // manual override
  incoming_port?: number;
  incoming_security?: string;     // "tls" | "starttls" | "plain"
  outgoing_host?: string;
  outgoing_port?: number;
  outgoing_security?: string;
}

interface AccountPrepareAddDto {
  account_id: string;
  config: AccountResolvedConfigDto;
}

interface AccountResolvedConfigDto {
  source: string;           // "preset" | "manual"
  domain: string;
  protocol: string;
  auth_hint?: string;
  auth_secret_label?: string;
  auth_help_url?: string;
  incoming: MailServerDto;
  outgoing: MailServerDto;
}

interface MailServerDto {
  host: string;
  port: number;
  security: string;         // "tls" | "starttls" | "plain"
}
```

```typescript
const result = await invoke<AccountPrepareAddDto>("account_prepare_add", {
  request: {
    email: "user@example.com",
    display_name: "John Doe",
    auth_type: "password",
  },
});
```

---

### `account_remove`

Delete an account and all associated credentials, blob references, and server config. Returns a summary of removed resources.

| | |
|---|---|
| **Command** | `account_remove` |
| **Sync/Async** | sync |
| **Parameters** | `AccountRemoveRequestDto` |
| **Returns** | `Result<AccountRemoveDto, string>` |

```typescript
interface AccountRemoveRequestDto {
  account_id: string;
}

interface AccountRemoveDto {
  account_id: string;
  removed_credentials: string[];  // credential kind names removed from keyring
  removed_blob_refs: number;      // count of blob references deleted
}
```

```typescript
const result = await invoke<AccountRemoveDto>("account_remove", {
  request: { account_id: "550e8400-..." },
});
```

---

### `account_update_profile`

Update display name and/or auth type for an existing account.

| | |
|---|---|
| **Command** | `account_update_profile` |
| **Sync/Async** | sync |
| **Parameters** | `AccountUpdateProfileRequestDto` |
| **Returns** | `Result<AccountDto, string>` |

```typescript
interface AccountUpdateProfileRequestDto {
  account_id: string;
  display_name: string;
  auth_type?: string;
}
```

---

### `account_set_status`

Manually override account status (e.g., force `needs_auth` to trigger re-authentication flow).

| | |
|---|---|
| **Command** | `account_set_status` |
| **Sync/Async** | sync |
| **Parameters** | `AccountSetStatusRequestDto` |
| **Returns** | `Result<AccountDto, string>` |

```typescript
interface AccountSetStatusRequestDto {
  account_id: string;
  status: string;  // "active" | "needs_auth"
}
```

---

### `account_validate_prepared`

Validate a prepared account by performing IMAP (and optionally SMTP) login probes. On success, stores credentials in the system keyring and sets the account to `active`.

| | |
|---|---|
| **Command** | `account_validate_prepared` |
| **Sync/Async** | async |
| **Parameters** | `AccountValidatePreparedRequestDto` |
| **Returns** | `Result<AccountValidatePreparedDto, string>` |

```typescript
interface AccountValidatePreparedRequestDto {
  account_id: string;
  username: string;
  imap_secret: string;
  smtp_secret?: string;
  validate_smtp?: boolean;  // default: true
}

interface AccountValidatePreparedDto {
  account_id: string;
  imap_ok: boolean;
  smtp_ok: boolean | null;
  status: string;  // "active"
}
```

---

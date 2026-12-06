## Notifications

### `notification_new_mail_candidate`

Evaluate whether a new mail should produce a desktop notification (without DND/time-of-day filtering). Used for the notification preview.

| | |
|---|---|
| **Command** | `notification_new_mail_candidate` |
| **Sync/Async** | sync |
| **Parameters** | `NewMailNotificationCandidateRequestDto` |
| **Returns** | `Result<NewMailNotificationDto | null, string>` |

```typescript
interface NewMailNotificationCandidateRequestDto {
  message_id: string;
  is_new_delivery: boolean;
  max_subject_chars?: number;  // default: 80
}

interface NewMailNotificationDto {
  account_id: string;
  folder_id: string;
  message_id: string;
  sender: string;
  subject: string;
  action_json: string;  // JSON-encoded click-action payload
}
```

---

### `notification_new_mail_decision`

Full notification decision pipeline: evaluates DND schedule, VIP bypass, priority, and suppressions.

| | |
|---|---|
| **Command** | `notification_new_mail_decision` |
| **Sync/Async** | sync |
| **Parameters** | `NewMailNotificationDecisionRequestDto` |
| **Returns** | `Result<NewMailNotificationDecisionDto | null, string>` |

```typescript
interface NewMailNotificationDecisionRequestDto {
  message_id: string;
  is_new_delivery: boolean;
  max_subject_chars?: number;
  minute_of_day: number;  // 0-1439, for DND evaluation
}

interface NewMailNotificationDecisionDto {
  notification: NewMailNotificationDto;
  priority: string;              // "low" | "normal" | "high"
  strong_reminder: boolean;
  suppressed_by_dnd: boolean;
}
```

---

### `notification_mark_delivered`

Record that a notification was actually shown to the user (for dedup / analytics).

| | |
|---|---|
| **Command** | `notification_mark_delivered` |
| **Sync/Async** | sync |
| **Parameters** | `MailNotificationDeliveredRequestDto` |
| **Returns** | `Result<(), string>` |

```typescript
interface MailNotificationDeliveredRequestDto {
  message_id: string;
  delivered_at_epoch_secs: number;
}
```

---

### `notification_preference_upsert`

Set notification preference for an account (optionally scoped to a specific folder).

| | |
|---|---|
| **Command** | `notification_preference_upsert` |
| **Sync/Async** | sync |
| **Parameters** | `NotificationPreferenceUpsertRequestDto` |
| **Returns** | `Result<NotificationPreferenceDto, string>` |

```typescript
interface NotificationPreferenceUpsertRequestDto {
  account_id: string;
  folder_id?: string;     // null = account-level default
  mode: string;           // "all" | "important" | "none"
  sound?: boolean;
}

interface NotificationPreferenceDto {
  account_id: string;
  folder_id: string | null;
  mode: string;
  sound: boolean;
}
```

```typescript
await invoke<NotificationPreferenceDto>("notification_preference_upsert", {
  request: {
    account_id: "...",
    mode: "important",
    sound: true,
  },
});
```

---

### `notification_preference_list`

List all notification preferences for an account.

| | |
|---|---|
| **Command** | `notification_preference_list` |
| **Sync/Async** | sync |
| **Parameters** | `NotificationPreferenceListRequestDto` |
| **Returns** | `Result<NotificationPreferenceDto[], string>` |

```typescript
interface NotificationPreferenceListRequestDto {
  account_id: string;
}
```

---

### `notification_preference_effective`

Get the effective (inherited) notification preference for an account + folder combination. Falls back to account-level if no folder-specific override exists.

| | |
|---|---|
| **Command** | `notification_preference_effective` |
| **Sync/Async** | sync |
| **Parameters** | `NotificationPreferenceEffectiveRequestDto` |
| **Returns** | `Result<NotificationPreferenceDto, string>` |

```typescript
interface NotificationPreferenceEffectiveRequestDto {
  account_id: string;
  folder_id?: string;
}
```

---

### `notification_preference_clear`

Delete a notification preference override (reverts to parent-level default).

| | |
|---|---|
| **Command** | `notification_preference_clear` |
| **Sync/Async** | sync |
| **Parameters** | `NotificationPreferenceClearRequestDto` |
| **Returns** | `Result<(), string>` |

```typescript
interface NotificationPreferenceClearRequestDto {
  account_id: string;
  folder_id?: string;
}
```

---

### `do_not_disturb_upsert`

Set the global Do Not Disturb schedule.

| | |
|---|---|
| **Command** | `do_not_disturb_upsert` |
| **Sync/Async** | sync |
| **Parameters** | `DoNotDisturbScheduleDto` |
| **Returns** | `Result<DoNotDisturbScheduleDto, string>` |

```typescript
interface DoNotDisturbScheduleDto {
  enabled: boolean;
  start_minute: number;      // 0-1439 (minutes since midnight)
  end_minute: number;
  suppress_vip?: boolean;    // if true, VIP senders also suppressed during DND
}
```

---

### `do_not_disturb_get`

Read the current DND schedule.

| | |
|---|---|
| **Command** | `do_not_disturb_get` |
| **Sync/Async** | sync |
| **Parameters** | _(none)_ |
| **Returns** | `Result<DoNotDisturbScheduleDto, string>` |

---

### `do_not_disturb_active`

Check whether DND is currently active for a given time and VIP status.

| | |
|---|---|
| **Command** | `do_not_disturb_active` |
| **Sync/Async** | sync |
| **Parameters** | `DoNotDisturbActiveRequestDto` |
| **Returns** | `Result<DoNotDisturbActiveDto, string>` |

```typescript
interface DoNotDisturbActiveRequestDto {
  minute_of_day: number;
  is_vip?: boolean;
}

interface DoNotDisturbActiveDto {
  active: boolean;
}
```

---

CREATE TABLE IF NOT EXISTS calendar_events (
    id TEXT PRIMARY KEY,
    account_id TEXT NOT NULL,
    title TEXT NOT NULL,
    start_epoch_secs INTEGER NOT NULL,
    end_epoch_secs INTEGER NOT NULL,
    all_day INTEGER NOT NULL DEFAULT 0,
    timezone TEXT NOT NULL,
    location TEXT,
    description TEXT,
    rrule TEXT,
    rev INTEGER NOT NULL DEFAULT 1,
    created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
    updated_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
    FOREIGN KEY(account_id) REFERENCES accounts(id) ON DELETE CASCADE
);

CREATE INDEX IF NOT EXISTS idx_calendar_events_range
    ON calendar_events(account_id, start_epoch_secs, end_epoch_secs);

CREATE TABLE IF NOT EXISTS calendar_event_attendees (
    event_id TEXT NOT NULL,
    display_name TEXT,
    address TEXT NOT NULL,
    PRIMARY KEY(event_id, address),
    FOREIGN KEY(event_id) REFERENCES calendar_events(id) ON DELETE CASCADE
);

CREATE TABLE IF NOT EXISTS calendar_reminders (
    id TEXT PRIMARY KEY,
    event_id TEXT NOT NULL,
    offset_minutes INTEGER NOT NULL,
    method TEXT NOT NULL,
    triggered INTEGER NOT NULL DEFAULT 0,
    FOREIGN KEY(event_id) REFERENCES calendar_events(id) ON DELETE CASCADE
);

CREATE INDEX IF NOT EXISTS idx_calendar_reminders_due
    ON calendar_reminders(triggered, event_id);

CREATE TABLE IF NOT EXISTS tasks (
    id TEXT PRIMARY KEY,
    account_id TEXT NOT NULL,
    title TEXT NOT NULL,
    description TEXT,
    due_at_epoch_secs INTEGER,
    reminder_at_epoch_secs INTEGER,
    priority TEXT NOT NULL,
    status TEXT NOT NULL,
    completed_at_epoch_secs INTEGER,
    source_account_id TEXT,
    source_message_id TEXT,
    rev INTEGER NOT NULL DEFAULT 1,
    created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
    updated_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
    FOREIGN KEY(account_id) REFERENCES accounts(id) ON DELETE CASCADE,
    FOREIGN KEY(source_message_id) REFERENCES messages(id) ON DELETE SET NULL
);

CREATE INDEX IF NOT EXISTS idx_tasks_account_status_due
    ON tasks(account_id, status, due_at_epoch_secs, priority);

CREATE TABLE IF NOT EXISTS calendar_sync_states (
    account_id TEXT NOT NULL,
    provider TEXT NOT NULL,
    calendar_id TEXT NOT NULL,
    cursor TEXT,
    ctag TEXT,
    delta_token TEXT,
    last_synced_at_epoch_secs INTEGER,
    last_error_json TEXT,
    updated_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
    PRIMARY KEY(account_id, provider, calendar_id),
    FOREIGN KEY(account_id) REFERENCES accounts(id) ON DELETE CASCADE
);

CREATE TABLE IF NOT EXISTS calendar_sync_operations (
    id TEXT PRIMARY KEY,
    account_id TEXT NOT NULL,
    provider TEXT NOT NULL,
    calendar_id TEXT NOT NULL,
    event_id TEXT,
    op_kind TEXT NOT NULL,
    status TEXT NOT NULL,
    payload_json TEXT,
    remote_etag TEXT,
    created_at_epoch_secs INTEGER NOT NULL,
    completed_at_epoch_secs INTEGER,
    error_json TEXT,
    created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
    updated_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
    FOREIGN KEY(account_id) REFERENCES accounts(id) ON DELETE CASCADE
);

CREATE INDEX IF NOT EXISTS idx_calendar_sync_operations_account_status
    ON calendar_sync_operations(account_id, status, created_at_epoch_secs);

CREATE TABLE IF NOT EXISTS calendar_sync_conflicts (
    id TEXT PRIMARY KEY,
    account_id TEXT NOT NULL,
    provider TEXT NOT NULL,
    calendar_id TEXT NOT NULL,
    event_id TEXT NOT NULL,
    local_rev INTEGER NOT NULL,
    remote_etag TEXT,
    remote_payload_json TEXT NOT NULL,
    detected_at_epoch_secs INTEGER NOT NULL,
    resolved_at_epoch_secs INTEGER,
    resolution TEXT,
    created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
    updated_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
    FOREIGN KEY(account_id) REFERENCES accounts(id) ON DELETE CASCADE
);

CREATE INDEX IF NOT EXISTS idx_calendar_sync_conflicts_account
    ON calendar_sync_conflicts(account_id, resolved_at_epoch_secs, detected_at_epoch_secs);

CREATE TABLE IF NOT EXISTS mail_notification_deliveries (
    account_id TEXT NOT NULL,
    message_id TEXT NOT NULL,
    delivered_at_epoch_secs INTEGER NOT NULL,
    created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
    PRIMARY KEY(account_id, message_id),
    FOREIGN KEY(account_id) REFERENCES accounts(id) ON DELETE CASCADE,
    FOREIGN KEY(message_id) REFERENCES messages(id) ON DELETE CASCADE
);

CREATE INDEX IF NOT EXISTS idx_mail_notification_deliveries_account
    ON mail_notification_deliveries(account_id, delivered_at_epoch_secs);

CREATE TABLE IF NOT EXISTS notification_intents (
    commit_id TEXT NOT NULL,
    account_id TEXT NOT NULL,
    message_id TEXT NOT NULL,
    folder_id TEXT NOT NULL,
    sender TEXT NOT NULL,
    subject TEXT NOT NULL,
    action_json TEXT NOT NULL,
    status TEXT NOT NULL DEFAULT 'pending',
    retry_count INTEGER NOT NULL DEFAULT 0,
    next_attempt_at_epoch_secs INTEGER NOT NULL DEFAULT 0,
    suppressed_reason TEXT,
    delivered_at_epoch_secs INTEGER,
    created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
    PRIMARY KEY(commit_id, message_id),
    FOREIGN KEY(account_id) REFERENCES accounts(id) ON DELETE CASCADE,
    FOREIGN KEY(message_id) REFERENCES messages(id) ON DELETE CASCADE
);

CREATE INDEX IF NOT EXISTS idx_notification_intents_pending
    ON notification_intents(status, created_at);

CREATE TABLE IF NOT EXISTS folder_delivery_baselines (
    account_id TEXT NOT NULL,
    folder_id TEXT NOT NULL,
    ready_at_epoch_secs INTEGER NOT NULL,
    PRIMARY KEY(account_id, folder_id),
    FOREIGN KEY(account_id) REFERENCES accounts(id) ON DELETE CASCADE,
    FOREIGN KEY(folder_id) REFERENCES folders(id) ON DELETE CASCADE
);

CREATE TABLE IF NOT EXISTS notification_preferences (
    account_id TEXT NOT NULL,
    folder_id TEXT NOT NULL DEFAULT '',
    mode TEXT NOT NULL,
    sound INTEGER NOT NULL DEFAULT 1,
    updated_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
    PRIMARY KEY(account_id, folder_id),
    FOREIGN KEY(account_id) REFERENCES accounts(id) ON DELETE CASCADE
);

CREATE INDEX IF NOT EXISTS idx_notification_preferences_account
    ON notification_preferences(account_id, folder_id);

CREATE TABLE IF NOT EXISTS do_not_disturb_schedule (
    id TEXT PRIMARY KEY CHECK (id = 'global'),
    enabled INTEGER NOT NULL,
    start_minute INTEGER NOT NULL,
    end_minute INTEGER NOT NULL,
    suppress_vip INTEGER NOT NULL DEFAULT 0,
    updated_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
);

CREATE TABLE IF NOT EXISTS crypto_keys (
    id TEXT PRIMARY KEY,
    account_id TEXT NOT NULL,
    identity_id TEXT,
    contact_id TEXT,
    email TEXT NOT NULL,
    normalized_email TEXT NOT NULL,
    kind TEXT NOT NULL,
    fingerprint TEXT NOT NULL,
    display_name TEXT,
    not_before_epoch_secs INTEGER,
    not_after_epoch_secs INTEGER,
    can_sign INTEGER NOT NULL DEFAULT 0,
    can_encrypt INTEGER NOT NULL DEFAULT 0,
    has_private_key INTEGER NOT NULL DEFAULT 0,
    trust_level TEXT NOT NULL,
    public_material_ref TEXT,
    private_material_ref TEXT,
    rev INTEGER NOT NULL DEFAULT 1,
    created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
    updated_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
    FOREIGN KEY(account_id) REFERENCES accounts(id) ON DELETE CASCADE,
    FOREIGN KEY(identity_id) REFERENCES identities(id) ON DELETE SET NULL,
    FOREIGN KEY(contact_id) REFERENCES contacts(id) ON DELETE SET NULL,
    UNIQUE(account_id, kind, fingerprint)
);

CREATE INDEX IF NOT EXISTS idx_crypto_keys_account_email
    ON crypto_keys(account_id, normalized_email, trust_level);

CREATE TABLE IF NOT EXISTS folder_local_meta (
    folder_id TEXT PRIMARY KEY,
    color TEXT,
    local_only INTEGER NOT NULL DEFAULT 0,
    sort_order INTEGER,
    FOREIGN KEY(folder_id) REFERENCES folders(id) ON DELETE CASCADE
);

CREATE TABLE IF NOT EXISTS saved_searches (
    id TEXT PRIMARY KEY,
    account_id TEXT,
    unavailable_account_id TEXT,
    name TEXT NOT NULL,
    query TEXT NOT NULL,
    color TEXT,
    sort_order INTEGER NOT NULL DEFAULT 0,
    created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
    FOREIGN KEY(account_id) REFERENCES accounts(id) ON DELETE CASCADE
);

CREATE INDEX IF NOT EXISTS idx_saved_searches_order
    ON saved_searches(sort_order, name);

CREATE TRIGGER IF NOT EXISTS saved_searches_preserve_scope_on_account_delete
BEFORE DELETE ON accounts
BEGIN
    UPDATE saved_searches
    SET unavailable_account_id = OLD.id, account_id = NULL
    WHERE account_id = OLD.id;
END;

CREATE TABLE IF NOT EXISTS sender_filters (
    id TEXT PRIMARY KEY,
    account_id TEXT,
    kind TEXT NOT NULL,
    scope TEXT NOT NULL,
    pattern TEXT NOT NULL,
    created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
    FOREIGN KEY(account_id) REFERENCES accounts(id) ON DELETE CASCADE,
    UNIQUE(account_id, kind, scope, pattern)
);

CREATE INDEX IF NOT EXISTS idx_sender_filters_account
    ON sender_filters(account_id);

CREATE TABLE IF NOT EXISTS bayes_meta (
    account_id TEXT PRIMARY KEY,
    spam_messages INTEGER NOT NULL DEFAULT 0,
    ham_messages INTEGER NOT NULL DEFAULT 0,
    FOREIGN KEY(account_id) REFERENCES accounts(id) ON DELETE CASCADE
);

CREATE TABLE IF NOT EXISTS bayes_tokens (
    account_id TEXT NOT NULL,
    token TEXT NOT NULL,
    spam_count INTEGER NOT NULL DEFAULT 0,
    ham_count INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY(account_id, token),
    FOREIGN KEY(account_id) REFERENCES accounts(id) ON DELETE CASCADE
);

CREATE TABLE IF NOT EXISTS mail_rules (
    id TEXT PRIMARY KEY,
    account_id TEXT NOT NULL,
    name TEXT NOT NULL,
    enabled INTEGER NOT NULL DEFAULT 1,
    priority INTEGER NOT NULL DEFAULT 0,
    match_kind TEXT NOT NULL,
    conditions_json TEXT NOT NULL,
    actions_json TEXT NOT NULL,
    stop_after_match INTEGER NOT NULL DEFAULT 0,
    created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
    FOREIGN KEY(account_id) REFERENCES accounts(id) ON DELETE CASCADE
);

CREATE INDEX IF NOT EXISTS idx_mail_rules_account
    ON mail_rules(account_id, priority, name);

CREATE TABLE IF NOT EXISTS forward_targets (
    id TEXT PRIMARY KEY,
    account_id TEXT NOT NULL,
    address TEXT NOT NULL,
    status TEXT NOT NULL DEFAULT 'pending',
    keep_copy INTEGER NOT NULL DEFAULT 1,
    created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
    FOREIGN KEY(account_id) REFERENCES accounts(id) ON DELETE CASCADE,
    UNIQUE(account_id, address)
);

CREATE TABLE IF NOT EXISTS vacation_replies (
    account_id TEXT NOT NULL,
    recipient TEXT NOT NULL,
    last_replied_epoch_secs INTEGER NOT NULL,
    PRIMARY KEY(account_id, recipient),
    FOREIGN KEY(account_id) REFERENCES accounts(id) ON DELETE CASCADE
);

CREATE TABLE IF NOT EXISTS rule_applied_actions (
    message_id TEXT NOT NULL,
    action_kind TEXT NOT NULL,
    argument TEXT NOT NULL,
    applied_at INTEGER NOT NULL,
    PRIMARY KEY (message_id, action_kind, argument),
    FOREIGN KEY(message_id) REFERENCES messages(id) ON DELETE CASCADE
);

CREATE TABLE IF NOT EXISTS temp_addresses (
    id TEXT PRIMARY KEY,
    address TEXT NOT NULL UNIQUE,
    domain TEXT NOT NULL,
    remote_id INTEGER,
    label TEXT,
    created_epoch_secs INTEGER NOT NULL
);

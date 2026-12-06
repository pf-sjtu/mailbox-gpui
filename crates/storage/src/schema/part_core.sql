PRAGMA foreign_keys = ON;

-- 独立于 accounts：未 pin 的临时邮箱也必须持久隔离不确定的外发结果。
CREATE TABLE IF NOT EXISTS temp_mail_send_attempts (
    scope TEXT NOT NULL,
    intent TEXT NOT NULL,
    fingerprint TEXT NOT NULL,
    status TEXT NOT NULL CHECK(status IN ('sending','accepted','rejected','needs_verification','confirmed_not_sent')),
    saved INTEGER,
    created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
    updated_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
    PRIMARY KEY(scope, intent)
);
CREATE INDEX IF NOT EXISTS idx_temp_mail_send_payload
    ON temp_mail_send_attempts(scope, fingerprint, status, updated_at);

CREATE TABLE IF NOT EXISTS schema_migrations (
    version INTEGER PRIMARY KEY,
    applied_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
);

CREATE TABLE IF NOT EXISTS protocol_folder_sync_states (
    account_id TEXT NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
    folder_id TEXT NOT NULL REFERENCES folders(id) ON DELETE CASCADE,
    kind TEXT NOT NULL,
    state TEXT NOT NULL,
    PRIMARY KEY(account_id, folder_id, kind)
);

CREATE TABLE IF NOT EXISTS compose_send_attempts (
    id TEXT PRIMARY KEY,
    account_id TEXT NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
    draft_message_id TEXT,
    rfc_message_id TEXT NOT NULL UNIQUE,
    status TEXT NOT NULL,
    remote_message_id TEXT,
    last_error TEXT,
    created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
    updated_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
);

CREATE INDEX IF NOT EXISTS idx_compose_send_attempts_draft_status
    ON compose_send_attempts(account_id, draft_message_id, status);

CREATE TABLE IF NOT EXISTS compose_send_recovery (
    attempt_id TEXT PRIMARY KEY REFERENCES compose_send_attempts(id) ON DELETE CASCADE,
    request_fingerprint TEXT NOT NULL,
    snapshot_ref TEXT,
    source_body_ref TEXT,
    receipt_acknowledged INTEGER NOT NULL DEFAULT 0
);

CREATE INDEX IF NOT EXISTS idx_compose_recovery_fingerprint
    ON compose_send_recovery(request_fingerprint);
CREATE INDEX IF NOT EXISTS idx_compose_recovery_blob
    ON compose_send_recovery(snapshot_ref);

CREATE TABLE IF NOT EXISTS accounts (
    id TEXT PRIMARY KEY,
    email TEXT NOT NULL,
    display_name TEXT NOT NULL,
    protocol TEXT NOT NULL,
    auth_type TEXT NOT NULL,
    status TEXT NOT NULL,
    sort_order INTEGER,
    created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
);

CREATE TABLE IF NOT EXISTS account_server_configs (
    account_id TEXT PRIMARY KEY,
    source TEXT NOT NULL,
    domain TEXT NOT NULL,
    incoming_host TEXT NOT NULL,
    incoming_port INTEGER NOT NULL,
    incoming_security TEXT NOT NULL,
    outgoing_host TEXT NOT NULL,
    outgoing_port INTEGER NOT NULL,
    outgoing_security TEXT NOT NULL,
    auth_hint TEXT NOT NULL,
    incoming_username TEXT,
    outgoing_username TEXT,
    updated_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
    FOREIGN KEY(account_id) REFERENCES accounts(id) ON DELETE CASCADE
);

CREATE TABLE IF NOT EXISTS account_proxy_configs (
    account_id TEXT PRIMARY KEY,
    proxy_kind TEXT NOT NULL,
    host TEXT NOT NULL,
    port INTEGER NOT NULL,
    username TEXT,
    updated_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
    FOREIGN KEY(account_id) REFERENCES accounts(id) ON DELETE CASCADE
);

CREATE TABLE IF NOT EXISTS account_receive_only (
    account_id TEXT PRIMARY KEY REFERENCES accounts(id) ON DELETE CASCADE
);

CREATE TABLE IF NOT EXISTS startup_repair_progress (
    kind TEXT PRIMARY KEY,
    cursor TEXT NOT NULL,
    completed INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS identities (
    id TEXT PRIMARY KEY,
    account_id TEXT NOT NULL,
    display_name TEXT NOT NULL,
    reply_to_display_name TEXT,
    reply_to_address TEXT,
    signature_id TEXT,
    is_default INTEGER NOT NULL DEFAULT 0,
    created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
    FOREIGN KEY(account_id) REFERENCES accounts(id) ON DELETE CASCADE,
    FOREIGN KEY(signature_id) REFERENCES signatures(id) ON DELETE SET NULL
);

CREATE UNIQUE INDEX IF NOT EXISTS idx_identities_default
    ON identities(account_id)
    WHERE is_default = 1;

CREATE TABLE IF NOT EXISTS signatures (
    id TEXT PRIMARY KEY,
    account_id TEXT NOT NULL,
    name TEXT NOT NULL,
    text_body TEXT NOT NULL,
    html_body TEXT,
    created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
    updated_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
    FOREIGN KEY(account_id) REFERENCES accounts(id) ON DELETE CASCADE
);

CREATE INDEX IF NOT EXISTS idx_signatures_account
    ON signatures(account_id, created_at);

CREATE TABLE IF NOT EXISTS mail_templates (
    id TEXT PRIMARY KEY,
    account_id TEXT NOT NULL,
    name TEXT NOT NULL,
    subject TEXT NOT NULL,
    text_body TEXT NOT NULL,
    html_body TEXT,
    created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
    updated_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
    FOREIGN KEY(account_id) REFERENCES accounts(id) ON DELETE CASCADE
);

CREATE INDEX IF NOT EXISTS idx_mail_templates_account
    ON mail_templates(account_id, created_at);

CREATE TABLE IF NOT EXISTS folders (
    id TEXT PRIMARY KEY,
    account_id TEXT NOT NULL,
    name TEXT NOT NULL,
    path TEXT NOT NULL,
    special_use TEXT,
    subscribed INTEGER NOT NULL DEFAULT 1,
    uid_validity INTEGER,
    uid_next INTEGER,
    highest_modseq INTEGER,
    parent_id TEXT,
    created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
    FOREIGN KEY(account_id) REFERENCES accounts(id) ON DELETE CASCADE,
    FOREIGN KEY(parent_id) REFERENCES folders(id) ON DELETE SET NULL,
    UNIQUE(account_id, path)
);

CREATE TABLE IF NOT EXISTS messages (
    id TEXT PRIMARY KEY,
    account_id TEXT NOT NULL,
    folder_id TEXT NOT NULL,
    from_display_name TEXT,
    from_address TEXT NOT NULL,
    subject TEXT NOT NULL,
    snippet TEXT NOT NULL,
    seen INTEGER NOT NULL DEFAULT 0,
    flagged INTEGER NOT NULL DEFAULT 0,
    pinned INTEGER NOT NULL DEFAULT 0,
    thread_id TEXT,
    thread_subject TEXT,
    has_attachment INTEGER NOT NULL DEFAULT 0,
    body_ref TEXT,
    body_partial INTEGER NOT NULL DEFAULT 0,
    rfc_message_id TEXT,
    in_reply_to TEXT,
    references_ids TEXT,
    snoozed_until_epoch INTEGER,
    snooze_return_folder_id TEXT,
    category_bucket TEXT,
    sub_kind TEXT,
    category_source TEXT,
    category_override TEXT,
    extracted_code TEXT,
    date_epoch INTEGER,
    created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
    FOREIGN KEY(account_id) REFERENCES accounts(id) ON DELETE CASCADE,
    FOREIGN KEY(folder_id) REFERENCES folders(id) ON DELETE CASCADE
);

-- 注意:依赖 pinned / thread_id 等后补列的索引不放这里。
-- 旧库 messages 表可能缺这些列,放进 SCHEMA_SQL 会让 execute_batch 在建索引时
-- 报 no-such-column,导致整个 migrate 失败。这些索引在 migrate() 中
-- ensure_column 之后再创建。

CREATE INDEX IF NOT EXISTS idx_folders_special_use
    ON folders(special_use);

CREATE TABLE IF NOT EXISTS message_flags (
    message_id TEXT NOT NULL,
    flag TEXT NOT NULL,
    PRIMARY KEY(message_id, flag),
    FOREIGN KEY(message_id) REFERENCES messages(id) ON DELETE CASCADE
);

CREATE TABLE IF NOT EXISTS message_labels (
    message_id TEXT NOT NULL,
    label TEXT NOT NULL,
    PRIMARY KEY(message_id, label),
    FOREIGN KEY(message_id) REFERENCES messages(id) ON DELETE CASCADE
);

CREATE TABLE IF NOT EXISTS imap_message_uids (
    account_id TEXT NOT NULL,
    folder_id TEXT NOT NULL,
    message_id TEXT NOT NULL UNIQUE,
    uid_validity INTEGER NOT NULL,
    uid INTEGER NOT NULL,
    rfc822_size INTEGER,
    PRIMARY KEY(account_id, folder_id, uid_validity, uid),
    FOREIGN KEY(account_id) REFERENCES accounts(id) ON DELETE CASCADE,
    FOREIGN KEY(folder_id) REFERENCES folders(id) ON DELETE CASCADE,
    FOREIGN KEY(message_id) REFERENCES messages(id) ON DELETE CASCADE
);

CREATE TABLE IF NOT EXISTS attachments (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    message_id TEXT NOT NULL,
    filename TEXT NOT NULL,
    mime_type TEXT NOT NULL,
    size INTEGER NOT NULL,
    blob_ref TEXT NOT NULL,
    is_inline INTEGER NOT NULL DEFAULT 0,
    content_id TEXT,
    created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
    FOREIGN KEY(message_id) REFERENCES messages(id) ON DELETE CASCADE
);

CREATE INDEX IF NOT EXISTS idx_attachments_message
    ON attachments(message_id);

-- blob 回收引用检查索引：filter_orphaned_blob_refs 的 EXISTS 探测依赖它们避免全表扫描。
CREATE INDEX IF NOT EXISTS idx_messages_body_ref
    ON messages(body_ref);
CREATE INDEX IF NOT EXISTS idx_attachments_blob_ref
    ON attachments(blob_ref);

CREATE VIRTUAL TABLE IF NOT EXISTS search_index USING fts5(
    message_id UNINDEXED,
    subject,
    body,
    sender,
    recipients,
    attachment_name,
    tokenize = 'unicode61'
);

-- FTS5 的 UNINDEXED 列不能用于快速逐消息删除；普通表索引负责定位虚表 rowid。
CREATE TABLE IF NOT EXISTS search_message_rows (
    fts_rowid INTEGER PRIMARY KEY,
    message_id TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_search_message_rows_message ON search_message_rows(message_id);
CREATE TRIGGER IF NOT EXISTS search_message_rows_delete AFTER DELETE ON search_message_rows
BEGIN
    DELETE FROM search_index WHERE rowid = OLD.fts_rowid;
END;
CREATE TRIGGER IF NOT EXISTS messages_search_rows_delete AFTER DELETE ON messages
BEGIN
    DELETE FROM search_message_rows WHERE message_id = OLD.id;
END;

CREATE TABLE IF NOT EXISTS search_position_gaps (
    message_id TEXT PRIMARY KEY REFERENCES messages(id) ON DELETE CASCADE,
    unresolved INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS body_cache_access (
    message_id TEXT PRIMARY KEY REFERENCES messages(id) ON DELETE CASCADE,
    body_ref TEXT NOT NULL,
    bytes INTEGER NOT NULL,
    accessed_at INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_body_cache_access_lru ON body_cache_access(accessed_at);

CREATE TABLE IF NOT EXISTS sync_states (
    account_id TEXT NOT NULL,
    folder_id TEXT NOT NULL,
    cursor_json TEXT NOT NULL DEFAULT '{}',
    last_synced_at TEXT,
    error_json TEXT,
    PRIMARY KEY(account_id, folder_id),
    FOREIGN KEY(account_id) REFERENCES accounts(id) ON DELETE CASCADE,
    FOREIGN KEY(folder_id) REFERENCES folders(id) ON DELETE CASCADE
);

-- 账户级 JMAP 同步 state（Mailbox/Email 各自的 state 字符串）。
CREATE TABLE IF NOT EXISTS jmap_account_states (
    account_id TEXT PRIMARY KEY,
    mailbox_state TEXT,
    email_state TEXT,
    bootstrap_json TEXT,
    last_synced_at TEXT,
    error_json TEXT,
    FOREIGN KEY(account_id) REFERENCES accounts(id) ON DELETE CASCADE
);

-- JMAP Email id 到本地消息映射。
CREATE TABLE IF NOT EXISTS jmap_message_ids (
    account_id TEXT NOT NULL,
    folder_id TEXT NOT NULL,
    message_id TEXT NOT NULL UNIQUE,
    email_id TEXT NOT NULL,
    bootstrap_generation TEXT,
    PRIMARY KEY(account_id, email_id),
    FOREIGN KEY(account_id) REFERENCES accounts(id) ON DELETE CASCADE,
    FOREIGN KEY(folder_id) REFERENCES folders(id) ON DELETE CASCADE,
    FOREIGN KEY(message_id) REFERENCES messages(id) ON DELETE CASCADE
);

CREATE TABLE IF NOT EXISTS outbox_operations (
    id TEXT PRIMARY KEY,
    account_id TEXT NOT NULL,
    op_kind TEXT NOT NULL,
    payload_json TEXT NOT NULL,
    status TEXT NOT NULL,
    retry_count INTEGER NOT NULL DEFAULT 0,
    cycle_retry_count INTEGER NOT NULL DEFAULT 0,
    next_attempt_at_epoch_secs INTEGER NOT NULL DEFAULT 0,
    claimed_at_epoch_secs INTEGER,
    claim_owner TEXT,
    requires_remote_verification INTEGER NOT NULL DEFAULT 0,
    next_verification_at_epoch_secs INTEGER NOT NULL DEFAULT 0,
    last_error_json TEXT,
    created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
    updated_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
    FOREIGN KEY(account_id) REFERENCES accounts(id) ON DELETE CASCADE
);

CREATE INDEX IF NOT EXISTS idx_outbox_pending
    ON outbox_operations(status, created_at);

CREATE INDEX IF NOT EXISTS idx_outbox_due
    ON outbox_operations(status, requires_remote_verification, next_attempt_at_epoch_secs, account_id, created_at);

CREATE TABLE IF NOT EXISTS scheduled_sends (
    id TEXT PRIMARY KEY,
    account_id TEXT NOT NULL,
    draft_message_id TEXT NOT NULL,
    scheduled_at_epoch_secs INTEGER NOT NULL,
    status TEXT NOT NULL,
    remote_message_id TEXT,
    last_error TEXT,
    claim_attempt_id TEXT,
    created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
    updated_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
    FOREIGN KEY(account_id) REFERENCES accounts(id) ON DELETE CASCADE,
    FOREIGN KEY(draft_message_id) REFERENCES messages(id) ON DELETE CASCADE
);

CREATE INDEX IF NOT EXISTS idx_scheduled_sends_due
    ON scheduled_sends(status, scheduled_at_epoch_secs);
CREATE INDEX IF NOT EXISTS idx_scheduled_sends_draft
    ON scheduled_sends(draft_message_id);

CREATE TABLE IF NOT EXISTS recipient_history (
    account_id TEXT NOT NULL,
    normalized_address TEXT NOT NULL,
    address TEXT NOT NULL,
    display_name TEXT,
    hit_count INTEGER NOT NULL DEFAULT 1,
    last_seen_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
    PRIMARY KEY (account_id, normalized_address)
);

CREATE TABLE IF NOT EXISTS contacts (
    id TEXT PRIMARY KEY,
    account_id TEXT NOT NULL,
    display_name TEXT NOT NULL,
    family_name TEXT,
    given_name TEXT,
    sort_key TEXT NOT NULL,
    source TEXT NOT NULL,
    organization TEXT,
    title TEXT,
    notes TEXT,
    vip INTEGER NOT NULL DEFAULT 0,
    is_deleted INTEGER NOT NULL DEFAULT 0,
    rev INTEGER NOT NULL DEFAULT 1,
    created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
    updated_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
    FOREIGN KEY(account_id) REFERENCES accounts(id) ON DELETE CASCADE
);

CREATE INDEX IF NOT EXISTS idx_contacts_account_sort
    ON contacts(account_id, is_deleted, sort_key COLLATE NOCASE);

CREATE TABLE IF NOT EXISTS contact_emails (
    id TEXT PRIMARY KEY,
    contact_id TEXT NOT NULL,
    address TEXT NOT NULL,
    normalized_address TEXT NOT NULL,
    kind TEXT NOT NULL,
    is_primary INTEGER NOT NULL DEFAULT 0,
    FOREIGN KEY(contact_id) REFERENCES contacts(id) ON DELETE CASCADE
);

CREATE UNIQUE INDEX IF NOT EXISTS idx_contact_emails_normalized
    ON contact_emails(normalized_address);

CREATE INDEX IF NOT EXISTS idx_contact_emails_contact
    ON contact_emails(contact_id, is_primary DESC, address COLLATE NOCASE);

CREATE TABLE IF NOT EXISTS contact_phones (
    id TEXT PRIMARY KEY,
    contact_id TEXT NOT NULL,
    number TEXT NOT NULL,
    kind TEXT NOT NULL,
    FOREIGN KEY(contact_id) REFERENCES contacts(id) ON DELETE CASCADE
);

CREATE INDEX IF NOT EXISTS idx_contact_phones_contact
    ON contact_phones(contact_id);

CREATE TABLE IF NOT EXISTS contact_groups (
    id TEXT PRIMARY KEY,
    account_id TEXT NOT NULL,
    name TEXT NOT NULL,
    color TEXT,
    sort_order INTEGER NOT NULL DEFAULT 0,
    rev INTEGER NOT NULL DEFAULT 1,
    created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
    updated_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
    FOREIGN KEY(account_id) REFERENCES accounts(id) ON DELETE CASCADE,
    UNIQUE(account_id, name)
);

CREATE INDEX IF NOT EXISTS idx_contact_groups_account
    ON contact_groups(account_id, sort_order, name COLLATE NOCASE);

CREATE TABLE IF NOT EXISTS contact_group_members (
    group_id TEXT NOT NULL,
    contact_id TEXT NOT NULL,
    PRIMARY KEY(group_id, contact_id),
    FOREIGN KEY(group_id) REFERENCES contact_groups(id) ON DELETE CASCADE,
    FOREIGN KEY(contact_id) REFERENCES contacts(id) ON DELETE CASCADE
);

CREATE INDEX IF NOT EXISTS idx_contact_group_members_contact
    ON contact_group_members(contact_id);


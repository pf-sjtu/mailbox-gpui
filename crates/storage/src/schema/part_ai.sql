-- AI 脱敏（ai-deid-gateway design D5）：
-- 全局实体字典（占位符 [[KIND_ordinal]] 的稳定编号来源）与邮件级 span 档案。
-- message_deid 必须位于 part_core 的 messages 之后以满足外键。
CREATE TABLE IF NOT EXISTS deid_entities (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    kind TEXT NOT NULL,
    normalized TEXT NOT NULL,
    original TEXT NOT NULL,
    ordinal INTEGER NOT NULL,
    created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
    last_used_at TEXT,
    UNIQUE(kind, normalized),
    UNIQUE(kind, ordinal)
);

CREATE TABLE IF NOT EXISTS message_deid (
    message_id TEXT NOT NULL,
    input_hash TEXT NOT NULL,
    policy_version TEXT NOT NULL,
    model_version TEXT NOT NULL,
    spans BLOB NOT NULL,
    created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
    PRIMARY KEY(message_id, input_hash),
    FOREIGN KEY(message_id) REFERENCES messages(id) ON DELETE CASCADE
);

CREATE INDEX IF NOT EXISTS idx_message_deid_message
    ON message_deid(message_id);

-- AI 自动分级：单封邮件的总结与重要度评分缓存。
-- summary 为已渲染的 Markdown 列表文本；failed 时 importance 为 NULL。
CREATE TABLE IF NOT EXISTS message_ai_summaries (
    message_id TEXT PRIMARY KEY,
    status TEXT NOT NULL,
    summary TEXT NOT NULL DEFAULT '',
    importance INTEGER,
    importance_adjust INTEGER NOT NULL DEFAULT 0,
    reviewed INTEGER NOT NULL DEFAULT 0,
    -- 评分来源：jev_envelope（仅信封级）/ jev_body（含正文）/ llm（权威，覆盖且不再触发 Jev）。
    -- NULL 表示历史行（视为 llm）。
    grade_source TEXT,
    category_bucket TEXT,
    sub_kind TEXT,
    extracted_code TEXT,
    model TEXT,
    truncated INTEGER NOT NULL DEFAULT 0,
    attempts INTEGER NOT NULL DEFAULT 0,
    last_error TEXT,
    updated_at_epoch INTEGER NOT NULL,
    FOREIGN KEY(message_id) REFERENCES messages(id) ON DELETE CASCADE
);

CREATE INDEX IF NOT EXISTS idx_msg_ai_importance
    ON message_ai_summaries(status, importance);

INSERT OR IGNORE INTO schema_migrations(version) VALUES (1);
INSERT OR IGNORE INTO schema_migrations(version) VALUES (2);
INSERT OR IGNORE INTO schema_migrations(version) VALUES (3);
INSERT OR IGNORE INTO schema_migrations(version) VALUES (4);
INSERT OR IGNORE INTO schema_migrations(version) VALUES (5);
INSERT OR IGNORE INTO schema_migrations(version) VALUES (6);
INSERT OR IGNORE INTO schema_migrations(version) VALUES (7);
INSERT OR IGNORE INTO schema_migrations(version) VALUES (8);
INSERT OR IGNORE INTO schema_migrations(version) VALUES (9);
INSERT OR IGNORE INTO schema_migrations(version) VALUES (10);
INSERT OR IGNORE INTO schema_migrations(version) VALUES (11);
INSERT OR IGNORE INTO schema_migrations(version) VALUES (12);
INSERT OR IGNORE INTO schema_migrations(version) VALUES (13);
INSERT OR IGNORE INTO schema_migrations(version) VALUES (14);
INSERT OR IGNORE INTO schema_migrations(version) VALUES (15);
INSERT OR IGNORE INTO schema_migrations(version) VALUES (16);
INSERT OR IGNORE INTO schema_migrations(version) VALUES (17);
INSERT OR IGNORE INTO schema_migrations(version) VALUES (18);
INSERT OR IGNORE INTO schema_migrations(version) VALUES (19);
INSERT OR IGNORE INTO schema_migrations(version) VALUES (20);
INSERT OR IGNORE INTO schema_migrations(version) VALUES (21);
INSERT OR IGNORE INTO schema_migrations(version) VALUES (22);
INSERT OR IGNORE INTO schema_migrations(version) VALUES (23);
INSERT OR IGNORE INTO schema_migrations(version) VALUES (24);
INSERT OR IGNORE INTO schema_migrations(version) VALUES (25);
INSERT OR IGNORE INTO schema_migrations(version) VALUES (26);
INSERT OR IGNORE INTO schema_migrations(version) VALUES (27);
INSERT OR IGNORE INTO schema_migrations(version) VALUES (28);
INSERT OR IGNORE INTO schema_migrations(version) VALUES (29);
INSERT OR IGNORE INTO schema_migrations(version) VALUES (30);
INSERT OR IGNORE INTO schema_migrations(version) VALUES (31);
INSERT OR IGNORE INTO schema_migrations(version) VALUES (32);
INSERT OR IGNORE INTO schema_migrations(version) VALUES (33);
INSERT OR IGNORE INTO schema_migrations(version) VALUES (34);
INSERT OR IGNORE INTO schema_migrations(version) VALUES (35);
INSERT OR IGNORE INTO schema_migrations(version) VALUES (36);
INSERT OR IGNORE INTO schema_migrations(version) VALUES (37);
INSERT OR IGNORE INTO schema_migrations(version) VALUES (38);
INSERT OR IGNORE INTO schema_migrations(version) VALUES (39);
INSERT OR IGNORE INTO schema_migrations(version) VALUES (40);
INSERT OR IGNORE INTO schema_migrations(version) VALUES (41);
INSERT OR IGNORE INTO schema_migrations(version) VALUES (42);
INSERT OR IGNORE INTO schema_migrations(version) VALUES (43);
INSERT OR IGNORE INTO schema_migrations(version) VALUES (44);
INSERT OR IGNORE INTO schema_migrations(version) VALUES (45);
INSERT OR IGNORE INTO schema_migrations(version) VALUES (46);
INSERT OR IGNORE INTO schema_migrations(version) VALUES (47);
INSERT OR IGNORE INTO schema_migrations(version) VALUES (48);
INSERT OR IGNORE INTO schema_migrations(version) VALUES (49);
INSERT OR IGNORE INTO schema_migrations(version) VALUES (50);
INSERT OR IGNORE INTO schema_migrations(version) VALUES (51);
INSERT OR IGNORE INTO schema_migrations(version) VALUES (52);
INSERT OR IGNORE INTO schema_migrations(version) VALUES (53);
INSERT OR IGNORE INTO schema_migrations(version) VALUES (54);

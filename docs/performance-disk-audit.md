# 性能 / 资源占用 / 磁盘保护审计

> 历史（WebView 时期）。本页记录 2026-07-24 的基线与当时未结项，当前测量与发布入口见 [工程流程](engineering-workflow.md)，原生 UI 回归见 [GPUI 自动迭代](ui-iteration.md)。

> as_of: 2026-07-24 · 静态代码 + Phase A 已落地部分实现。  
> 真实用户库定量采样仍建议在阶段 0 补齐。

## 1. 已做对的部分（基线）

| 点 | 说明 |
|---|---|
| 列表分页 | 统一收件箱 / 文件夹列表默认 100 条，信封查询不读 body blob |
| 正文按需 | `message_get_body` 才下载并缓存 blob |
| 搜索热路径 | 不 bulk reindex；启动后台补索引 |
| SQLite WAL | `journal_mode=WAL` + `busy_timeout=15s` + `synchronous=NORMAL` |
| 账户删除 | keyring + `account_blob_refs` 清 blob |
| 同步容错 | 逐文件夹上报错误 |

## 2. Phase A 已实现（2026-07-24）

| ID | 实现 |
|---|---|
| **PERF-01 / 01b / 01c** | `MailboxStore::open`：若 `schema_migrations` 已达 `SCHEMA_VERSION` 则 **跳过** 全量 migrate（含 heal / `backfill_message_thread_ids`） |
| **DISK-06** | `pragma cache_size=-20000`、`temp_store=MEMORY` |
| **DISK-01 / 01b / 01c** | 删消息 / 删夹 / junk / purge 收集 blob → 过滤共享 ref → `BlobStore::delete_refs`；copy 共享 body 不误删 |
| **DISK-02 / 07** | 维护 worker：启动延迟 + 24h 周期；junk 默认 30 天；trash 默认 0（关），settings `storage.trash_retention_days` 可开 |
| **DISK-03** | 维护轮次 `PRAGMA wal_checkpoint(TRUNCATE)` |
| orphan GC | 对比 blobs 目录与 DB refs，每轮最多 500 个 |
| 度量 | Tauri `storage_usage` / `storage_maintenance_run` |
| **UI-01** | `MessageList` 行 `React.memo` |
| sync 接线 | `ImapFolderSyncRequest.blob_dir`：UIDVALIDITY purge / 远端删除本地清理 blob |

### 配置（`settings.json` → `storage`）

```json
{
  "storage": {
    "junk_retention_days": 30,
    "trash_retention_days": 0,
    "orphan_gc_enabled": true
  }
}
```

## 3. 仍待（Phase B+）

| ID | 说明 |
|---|---|
| **PERF-02 / 12** | 进程内连接复用；`Connection` 为 `!Send`，需 thread-local 或 DB 专用线程 |
| **PERF-03** | 列表虚拟滚动 |
| **PERF-04** | 筛选下推 SQL |
| **PERF-05** | 同步范围 / 并发上限 |
| **PERF-06** | `App.tsx` 状态拆分 |
| **PERF-08** | body 缓存配额 LRU |
| **DISK-04 UI** | 设置页绑定 `storage_usage` / 一键清理 |
| **SEC-IO** | 大附件流式 IPC |

## 4. 验收（Phase A）

- [x] 两次 open 最新 schema 可短路 migrate（`reopen_skips_migrate_when_schema_current`）  
- [x] 删除含 body+附件后 orphan refs 可删文件  
- [x] 共享 body_ref 不误删  
- [ ] 真实环境一周观察 wal / blobs 体积（需用户库）  
- [ ] 当前发布复验按 [正式 ARM64 Release 门禁](engineering-workflow.md#完整交付门禁) 执行。

## 5. 原则

删除路径：**先收集 refs → 删 SQLite 行 → `filter_orphaned_blob_refs` → 删文件**。  
禁止在仍有 message/attachment 引用时删共享 blob。

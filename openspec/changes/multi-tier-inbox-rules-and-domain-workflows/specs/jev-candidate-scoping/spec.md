# Jev Candidate Scoping

## Purpose

收口 Jev（L1）先验评分候选集查询与统计口径，确保算力仅投入近 90 天活跃账户的有效邮件，且正确识别正文占位引用避免无效重跑。

## ADDED Requirements

### Requirement: Scope Jev Candidates to Active Non-Excluded Recent Messages

系统 SHALL 在 `list_jev_grade_candidates` 与 `count_jev_grades` 中实施一致的候选集过滤条件。

#### Scenario: Exclude disabled accounts, special folders, EWS placeholders, and stale messages
- **WHEN** 查询待评分候选邮件或统计 Jev 进度计数时
- **THEN** 查询 MUST 仅包含关联账户 `accounts.status = 'active'` 的邮件；
- **AND** MUST 排除 `folders.special_use` 属于 `'trash'`、`'junk'`、`'sent'`、`'drafts'` 的邮件；
- **AND** MUST 仅纳入近 90 天内（基于 `COALESCE(date_epoch, strftime('%s', created_at))`）的邮件；
- **AND** 正文阶段升级判断 MUST 排除 `body_ref LIKE 'ews-item:%'` 占位符（仅真实落盘正文才视为 `body` 阶段就绪）。

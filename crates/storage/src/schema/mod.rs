//! `SQLite` 建表/迁移 DDL 常量（SQL 文本拆到同目录 .sql，编译期内嵌）。

pub(crate) const SCHEMA_SQL: &str = concat!(
    include_str!("part_core.sql"),
    include_str!("part_features.sql"),
    include_str!("part_ai.sql"),
);

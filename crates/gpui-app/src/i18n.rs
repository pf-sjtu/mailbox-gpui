//! 双语目录与本地格式。日期时间接收调用者已换算的本地值。

use std::{collections::BTreeMap, sync::OnceLock};

use chrono::{Datelike, NaiveDate, NaiveTime};

/// 界面语言。
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Locale {
    /// 简体中文。
    #[default]
    ZhCn,
    /// 美国英语。
    EnUs,
}

/// 当前窗口的双语查询与格式化器。
#[derive(Clone, Copy, Debug, Default)]
pub struct I18n(Locale);

type Catalog = BTreeMap<String, [String; 2]>;

fn catalog() -> &'static Catalog {
    static CATALOG: OnceLock<Catalog> = OnceLock::new();
    CATALOG.get_or_init(|| {
        let mut existing: Catalog = serde_json::from_str(include_str!("catalog.json"))
            .expect("内置 Mailbox 字典必须是合法 JSON");
        existing.extend(
            NATIVE
                .iter()
                .map(|&(key, zh, en)| (key.to_owned(), [zh.to_owned(), en.to_owned()])),
        );
        existing
    })
}

/// 返回产品目录支持的所有消息键。
pub fn keys() -> impl ExactSizeIterator<Item = &'static str> {
    catalog().keys().map(String::as_str)
}

impl I18n {
    /// 创建指定语言的查询器。
    #[must_use]
    pub const fn new(locale: Locale) -> Self {
        Self(locale)
    }

    /// 当前语言。
    #[must_use]
    pub const fn locale(self) -> Locale {
        self.0
    }

    /// 查询结构化键，两种语言使用相同键空间。
    #[must_use]
    pub fn get(self, key: &str) -> Option<&'static str> {
        catalog()
            .get(key)
            .map(|messages| messages[usize::from(self.0 == Locale::EnUs)].as_str())
    }

    /// 查询已知键。未知键以键名显示，便于定位。
    #[must_use]
    pub fn text(self, key: &str) -> &str {
        self.get(key).unwrap_or(key)
    }

    /// 格式化本地日期。
    #[must_use]
    pub fn date(self, date: NaiveDate) -> String {
        date.format(match self.0 {
            Locale::ZhCn => "%Y年%-m月%-d日",
            Locale::EnUs => "%b %-d, %Y",
        })
        .to_string()
    }

    /// 列表日期按本地日期显示时间、月日或跨年日期。
    #[must_use]
    pub fn short_mail_date(self, date: NaiveDate, time: NaiveTime, today: NaiveDate) -> String {
        if date == today {
            return time.format("%H:%M").to_string();
        }
        date.format(if date.year() != today.year() {
            "%Y/%m/%d"
        } else if self.0 == Locale::ZhCn {
            "%-m月%-d日"
        } else {
            "%b %-d"
        })
        .to_string()
    }

    /// 格式化本地时间。
    #[must_use]
    pub fn time(self, time: NaiveTime) -> String {
        time.format(match self.0 {
            Locale::ZhCn => "%H:%M",
            Locale::EnUs => "%-I:%M %p",
        })
        .to_string()
    }

    /// 格式化本地日期与时间。
    #[must_use]
    pub fn date_time(self, date: NaiveDate, time: NaiveTime) -> String {
        let separator = if self.0 == Locale::ZhCn { " " } else { " at " };
        format!("{}{separator}{}", self.date(date), self.time(time))
    }

    /// 使用 IEC 进制格式化字节大小。
    #[must_use]
    pub fn bytes(self, bytes: u64) -> String {
        if bytes < 1024 {
            return match self.0 {
                Locale::ZhCn => format!("{bytes} 字节"),
                Locale::EnUs if bytes == 1 => "1 byte".to_owned(),
                Locale::EnUs => format!("{bytes} bytes"),
            };
        }
        let exponent = (bytes.ilog2() / 10).min(6);
        let divisor = 1_u128 << (exponent * 10);
        let tenths = (u128::from(bytes) * 10 + divisor / 2) / divisor;
        let unit = ["", "KiB", "MiB", "GiB", "TiB", "PiB", "EiB"][exponent as usize];
        format!("{}.{:01} {unit}", tenths / 10, tenths % 10)
    }

    /// 格式化未读计数徽标。
    #[must_use]
    pub fn unread(self, unread: u64) -> String {
        if unread > 999 {
            "999+".to_owned()
        } else {
            unread.to_string()
        }
    }
}

const NATIVE: &[(&str, &str, &str)] = &[
    (
        "native.reader.quoteExpand",
        "展开历史引用",
        "Expand quoted history",
    ),
    (
        "native.reader.quoteCollapse",
        "折叠历史引用",
        "Collapse quoted history",
    ),
    (
        "native.reader.tableTruncated",
        "表格超出显示上限",
        "Table exceeds the display limit",
    ),
    (
        "native.reader.documentTruncated",
        "邮件超过原生阅读上限",
        "Message exceeds the native reading limit",
    ),
    (
        "native.reader.originalLight",
        "原始浅色背景",
        "Original light background",
    ),
    (
        "native.reader.themeBackground",
        "使用主题背景",
        "Use theme background",
    ),
    (
        "native.reader.browserPreview",
        "安全浏览器预览",
        "Safe browser preview",
    ),
    (
        "native.reader.imageUnavailable",
        "图片不可用",
        "Image unavailable",
    ),
    (
        "native.reader.remoteBlocked",
        "已阻止远程图片",
        "Remote image blocked",
    ),
    (
        "native.reader.remoteBlockedCount",
        "已阻止 {count} 张远程图片",
        "{count} remote images blocked",
    ),
    (
        "native.reader.openLink",
        "打开外部链接",
        "Open external link",
    ),
    ("native.reader.search", "查找正文", "Find in message"),
    (
        "native.reader.whatNext",
        "选择邮件开始阅读",
        "Select a message to read",
    ),
    (
        "native.reader.noMatches",
        "没有匹配的邮件",
        "No matching messages",
    ),
    ("native.shell.trayShow", "显示主窗口", "Show main window"),
    ("native.shell.trayQuit", "退出", "Quit"),
    ("native.shell.demoInbox", "统一收件箱", "Unified inbox"),
    ("native.shell.search", "搜索邮件", "Search mail"),
    (
        "native.shell.demoSubject",
        "桌面客户端迁移进度",
        "Desktop client migration update",
    ),
    ("native.shell.demoSender", "项目团队", "Project team"),
    (
        "native.shell.demoPreview",
        "本周进展、验收清单和历史讨论。",
        "This week’s progress, acceptance checks, and earlier discussion.",
    ),
    (
        "native.shell.demoSubject2",
        "明日的项目同步",
        "Tomorrow’s project check-in",
    ),
    ("native.shell.demoSender2", "运营团队", "Operations"),
    (
        "native.shell.demoPreview2",
        "会议议程和准备事项。",
        "Agenda and preparation notes.",
    ),
    (
        "native.shell.demoSubject3",
        "12 月工作区笔记",
        "December workspace notes",
    ),
    ("native.shell.demoSender3", "设计团队", "Design team"),
    (
        "native.shell.demoPreview3",
        "侧栏、列表和阅读器的交互更新。",
        "Interaction updates for navigation, list, and reader.",
    ),
    ("native.shell.locked", "邮箱已锁定", "Mailbox is locked"),
    ("native.shell.unlock", "解锁演示", "Unlock demo"),
    ("native.shell.commandPalette", "命令面板", "Command palette"),
    (
        "native.shell.demoDetails",
        "原生阅读器的布局和隐私检查",
        "Layout and privacy checks for the native reader",
    ),
    ("native.shell.dismiss", "关闭", "Dismiss"),
    (
        "native.shell.noHandler",
        "演示中未连接邮件服务",
        "Mail services are unavailable in this demo",
    ),
    ("native.actions.move", "移动邮件", "Move message"),
    ("native.actions.label", "标记标签", "Label message"),
    ("native.actions.snooze", "稍后提醒", "Snooze message"),
    ("native.actions.select", "切换选择", "Toggle selection"),
    ("native.actions.sync", "立即同步", "Sync now"),
    ("native.actions.lock", "锁定应用", "Lock application"),
    ("native.actions.sidebar", "切换侧栏", "Toggle sidebar"),
    (
        "native.actions.density",
        "切换列表密度",
        "Toggle list density",
    ),
];

#[cfg(test)]
mod tests {
    use super::{I18n, Locale, keys};
    use chrono::{NaiveDate, NaiveTime};

    #[test]
    fn list_sort_short_labels_are_bilingual() {
        let zh = I18n::new(Locale::ZhCn);
        let en = I18n::new(Locale::EnUs);
        for (key, chinese, english) in [
            ("native.search.sortShortNewest", "最新", "Newest"),
            ("native.search.sortShortOldest", "最早", "Oldest"),
            ("native.search.sortShortSender", "发件人", "Sender"),
            ("native.search.sortShortSubject", "主题", "Subject"),
            ("native.search.sortShortRelevance", "相关度", "Relevance"),
        ] {
            assert_eq!(zh.get(key), Some(chinese), "{key}");
            assert_eq!(en.get(key), Some(english), "{key}");
        }
    }

    fn placeholders(text: &str) -> Vec<&str> {
        let mut result = text
            .split('{')
            .skip(1)
            .filter_map(|piece| piece.split_once('}').map(|(name, _)| name))
            .collect::<Vec<_>>();
        result.sort_unstable();
        result
    }

    #[test]
    fn translated_catalog_preserves_placeholders_without_han_in_english() {
        let zh = I18n::new(Locale::ZhCn);
        let en = I18n::new(Locale::EnUs);
        for key in keys() {
            let chinese = zh.get(key).unwrap();
            let english = en.get(key).unwrap();
            assert!(
                !chinese.trim().is_empty() && !english.trim().is_empty(),
                "{key}"
            );
            assert_eq!(placeholders(chinese), placeholders(english), "{key}");
            assert!(
                !english.chars().any(|c| matches!(c, '\u{3400}'..='\u{9fff}' | '\u{f900}'..='\u{faff}' | '\u{20000}'..='\u{323af}')),
                "{key}: {english}"
            );
        }
        assert_eq!(en.text("missing.translation"), "missing.translation");
    }

    #[test]
    fn mail_dates_and_badges_use_local_day_and_display_boundaries() {
        let zh = I18n::new(Locale::ZhCn);
        let en = I18n::new(Locale::EnUs);
        let today = NaiveDate::from_ymd_opt(2026, 12, 3).unwrap();
        let yesterday = today.pred_opt().unwrap();
        let last_year = NaiveDate::from_ymd_opt(2025, 12, 3).unwrap();
        let time = NaiveTime::from_hms_opt(18, 9, 0).unwrap();
        for i18n in [zh, en] {
            assert_eq!(i18n.short_mail_date(today, time, today), "18:09");
            assert_eq!(i18n.short_mail_date(last_year, time, today), "2025/12/03");
        }
        assert_eq!(zh.short_mail_date(yesterday, time, today), "12月2日");
        assert_eq!(en.short_mail_date(yesterday, time, today), "Dec 2");
        assert_eq!(zh.date_time(today, time), "2026年12月3日 18:09");
        assert_eq!(en.date_time(today, time), "Dec 3, 2026 at 6:09 PM");
        assert_eq!(zh.bytes(0), "0 字节");
        assert_eq!(en.bytes(1), "1 byte");
        assert_eq!(en.bytes(1023), "1023 bytes");
        assert_eq!(en.bytes(1536), "1.5 KiB");
        assert_eq!(en.bytes(u64::MAX), "16.0 EiB");
        assert_eq!(zh.unread(999), "999");
        assert_eq!(en.unread(1000), "999+");
    }
}

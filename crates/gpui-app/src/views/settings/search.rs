//! 设置目录、搜索与深链使用的同一份索引。
use super::{SettingsTab, tr};
use crate::{i18n::I18n, views::icons::IconName};

/// 设置目录中的任务分类。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SettingsCategory {
    /// 邮件账户和发信身份。
    Accounts,
    /// 同步计划和通知。
    Mail,
    /// 界面配色和布局。
    Appearance,
    /// 凭据、本机资料和脱敏。
    Privacy,
    /// 模型访问和分诊。
    Ai,
    /// 本机集成和诊断。
    Advanced,
}

impl SettingsCategory {
    pub(super) const ALL: [Self; 6] = [
        Self::Accounts,
        Self::Mail,
        Self::Appearance,
        Self::Privacy,
        Self::Ai,
        Self::Advanced,
    ];

    /// 用户可见的分类名称。
    #[must_use]
    pub fn label(self, i18n: I18n) -> &'static str {
        let (zh, en, _, _, _) = self.metadata();
        tr(i18n, zh, en)
    }

    pub(super) fn description(self, i18n: I18n) -> &'static str {
        let (_, _, zh, en, _) = self.metadata();
        tr(i18n, zh, en)
    }

    pub(super) fn icon(self) -> IconName {
        self.metadata().4
    }

    fn metadata(
        self,
    ) -> (
        &'static str,
        &'static str,
        &'static str,
        &'static str,
        IconName,
    ) {
        match self {
            Self::Accounts => (
                "账户",
                "Accounts",
                "邮件账户、发信身份与签名",
                "Mail accounts, sender identities and signatures",
                IconName::UserRound,
            ),
            Self::Mail => (
                "收发与提醒",
                "Mail & alerts",
                "更新邮件、桌面提醒与免打扰",
                "Sync, desktop alerts and quiet hours",
                IconName::Bell,
            ),
            Self::Appearance => (
                "外观",
                "Appearance",
                "主题、语言与列表布局",
                "Theme, language and list layout",
                IconName::Sun,
            ),
            Self::Privacy => (
                "隐私与安全",
                "Privacy & security",
                "应用锁、邮件密钥、本机存储与外发脱敏",
                "App lock, mail keys, local storage and redaction",
                IconName::Lock,
            ),
            Self::Ai => (
                "AI",
                "AI",
                "外发授权、模型和自动分诊",
                "External access, models and automatic triage",
                IconName::Sparkles,
            ),
            Self::Advanced => (
                "高级",
                "Advanced",
                "本机接口、临时邮箱服务、开机启动与诊断",
                "Local API, temporary mail, startup and diagnostics",
                IconName::Settings,
            ),
        }
    }

    pub(super) fn default_tab(self) -> SettingsTab {
        match self {
            Self::Accounts => SettingsTab::Accounts,
            Self::Mail => SettingsTab::Sync,
            Self::Appearance => SettingsTab::Appearance,
            Self::Privacy => SettingsTab::Security,
            Self::Ai => SettingsTab::Ai,
            Self::Advanced => SettingsTab::Agents,
        }
    }

    pub(super) fn for_tab(tab: SettingsTab) -> Self {
        match tab {
            SettingsTab::Accounts | SettingsTab::Signatures => Self::Accounts,
            SettingsTab::Sync | SettingsTab::Notifications => Self::Mail,
            SettingsTab::Appearance => Self::Appearance,
            SettingsTab::Security => Self::Privacy,
            SettingsTab::Ai => Self::Ai,
            SettingsTab::Agents
            | SettingsTab::TempMail
            | SettingsTab::Stats
            | SettingsTab::Unsubscribe => Self::Advanced,
        }
    }
}

/// 可搜索、可聚焦的设置项。
#[derive(Debug)]
pub struct SettingEntry {
    /// 持久稳定的定位标识。
    pub id: &'static str,
    /// 设置目录中的类别。
    pub category: SettingsCategory,
    pub(in crate::views) tab: SettingsTab,
    pub(super) anchor: &'static str,
    zh: &'static str,
    en: &'static str,
    zh_purpose: &'static str,
    en_purpose: &'static str,
    keywords: &'static str,
}

impl SettingEntry {
    /// 当前语言下的控件名称。
    #[must_use]
    pub fn name(&self, i18n: I18n) -> &'static str {
        tr(i18n, self.zh, self.en)
    }

    /// 当前语言下的用途。
    #[must_use]
    pub fn purpose(&self, i18n: I18n) -> &'static str {
        tr(i18n, self.zh_purpose, self.en_purpose)
    }

    /// 搜索结果应展示的实际位置。
    #[must_use]
    pub fn location(&self, i18n: I18n) -> &'static str {
        if matches!(self.tab, SettingsTab::Stats | SettingsTab::Unsubscribe) {
            tr(i18n, "工具", "Tools")
        } else {
            self.category.label(i18n)
        }
    }
}

macro_rules! entry {
    ($class:literal, $id:literal, $category:ident, $tab:ident, $anchor:literal, $zh:literal, $en:literal, $why:literal, $purpose:literal, $keywords:literal) => {
        SettingEntry {
            id: concat!("settings.", $class, ".", $id),
            category: SettingsCategory::$category,
            tab: SettingsTab::$tab,
            anchor: $anchor,
            zh: $zh,
            en: $en,
            zh_purpose: $why,
            en_purpose: $purpose,
            keywords: $keywords,
        }
    };
}

#[rustfmt::skip]
pub(super) static SETTINGS: &[SettingEntry] = &[
    entry!("accounts", "connection", Accounts, Accounts, "account-details", "邮件账户", "Mail accounts", "查看账户连接和权限", "Review account connectivity and permissions", "重连 重新授权 connection revalidate authentication"),
    entry!("accounts", "add", Accounts, Accounts, "add-account", "添加账户", "Add account", "连接另一封邮箱", "Connect another mailbox", "IMAP POP3 SMTP Exchange OAuth"),
    entry!("accounts", "identity", Accounts, Signatures, "identity-name", "发信身份", "Sender identity", "设置发信人显示名称", "Set the sender display name", "撰写 显示名 From compose identity"),
    entry!("accounts", "default-identity", Accounts, Signatures, "identity-make-default", "默认发信身份", "Default sender identity", "为此账户设置默认发信身份", "Choose this account’s default sender identity", "发件人 sender default"),
    entry!("accounts", "signature-name", Accounts, Signatures, "signature-name", "签名名称", "Signature name", "命名方便复用的邮件签名", "Name a reusable mail signature", "签名 signature"),
    entry!("accounts", "signature", Accounts, Signatures, "signature-body", "签名正文", "Signature body", "编辑附在发信末尾的内容", "Edit the content added to outgoing mail", "撰写 落款 compose signature"),
    entry!("mail", "automatic-sync", Mail, Sync, "sync-auto", "自动同步", "Automatic sync", "定期更新账户中的邮件", "Check accounts periodically for new mail", "收信 polling receive"),
    entry!("mail", "subscribed-folders", Mail, Sync, "sync-subscribed", "仅同步订阅文件夹", "Sync subscribed folders only", "限制服务器文件夹的同步范围", "Limit which server folders are synced", "IMAP 文件夹 folder subscription"),
    entry!("mail", "poll-interval", Mail, Sync, "sync-minutes", "轮询间隔", "Polling interval", "设置自动收信的检查间隔", "Set how often to check for new mail", "分钟 minutes"),
    entry!("mail", "history", Mail, Sync, "sync-days", "历史回溯", "Sync history", "设置新账户首次同步的邮件范围", "Set how far back new accounts sync", "天数 days historical"),
    entry!("mail", "desktop-alerts", Mail, Notifications, "notification-system", "系统通知", "Desktop notifications", "为新邮件显示系统提醒", "Show desktop alerts for new mail", "通知 toast alerts"),
    entry!("mail", "alert-sound", Mail, Notifications, "notification-sound", "系统提示音", "Notification sound", "控制新邮件的全局提示音", "Control the global sound for incoming mail", "声音 提醒 audio"),
    entry!("mail", "quiet-hours", Mail, Notifications, "dnd-enabled", "免打扰", "Do not disturb", "在指定的本地时段暂停普通通知", "Pause routine alerts during local quiet hours", "勿扰 quiet hours DND"),
    entry!("mail", "quiet-start", Mail, Notifications, "dnd-start", "免打扰开始时间", "Quiet hours start", "设置免打扰时段的起点", "Set when quiet hours begin", "时段 time"),
    entry!("mail", "quiet-end", Mail, Notifications, "dnd-end", "免打扰结束时间", "Quiet hours end", "设置免打扰时段的终点", "Set when quiet hours end", "时段 time"),
    entry!("mail", "quiet-vip", Mail, Notifications, "dnd-vip", "免打扰时允许 VIP", "Allow VIPs during quiet hours", "静音时继续提醒重要联系人", "Allow alerts for important contacts while muted", "VIP 例外 exceptions"),
    entry!("mail", "account-alerts", Mail, Notifications, "account-alerts", "账户提醒方式", "Account alerts", "按账户选择完整提醒、计数或静默", "Choose full alerts, counts or silence per account", "账户 通知方式 silent reminder"),
    entry!("appearance", "palette", Appearance, Appearance, "appearance-palette", "配色", "Palette", "切换界面的颜色组合", "Change the app’s color palette", "主题 theme colors"),
    entry!("appearance", "mode", Appearance, Appearance, "appearance-mode", "明暗模式", "Color mode", "选择浅色、深色或随系统变化", "Choose light, dark or system mode", "dark light 系统 主题"),
    entry!("appearance", "density", Appearance, Appearance, "appearance-density", "列表密度", "List density", "调整邮件列表行间距", "Adjust spacing in the mail list", "紧凑 标准 compact"),
    entry!("appearance", "navigation", Appearance, Appearance, "appearance-mobile", "窄屏导航", "Narrow navigation", "选择标签栏或抽屉", "Choose tabs or a drawer on narrow windows", "布局 mobile drawer"),
    entry!("appearance", "language", Appearance, Appearance, "appearance-language", "语言", "Language", "选择简体中文或英文", "Choose Simplified Chinese or English", "语言 locale"),
    entry!("privacy", "app-lock", Privacy, Security, "lock-secret", "应用锁", "App lock", "设置离开应用时保护本机资料的口令", "Protect local data with an app passphrase", "锁定 密码 passphrase"),
    entry!("privacy", "idle-timeout", Privacy, Security, "lock-timeout", "自动锁定", "Auto-lock timeout", "设置空闲多久之后锁定", "Set the idle time before locking", "空闲 idle"),
    entry!("privacy", "encryption", Privacy, Security, "database-encryption-toggle", "数据库加密", "Database encryption", "管理本机数据库加密策略", "Manage local database encryption", "SQLCipher 加密 storage"),
    entry!("privacy", "keys", Privacy, Security, "mail-keys", "邮件密钥", "Mail keys", "检查账户密钥、信任级别和指纹", "Inspect account keys, trust and fingerprints", "指纹 信任 trust fingerprint"),
    entry!("privacy", "body-quota", Privacy, Security, "storage-limit", "正文配额", "Body cache quota", "限制可重新下载的正文缓存", "Limit storage for mail bodies that can be downloaded again", "存储 容量 磁盘 缓存 storage disk size"),
    entry!("privacy", "storage", Privacy, Security, "usage-refresh", "本机用量", "Local storage usage", "查看数据库和缓存占用", "Check database and cache usage", "数据库 磁盘 WAL blob"),
    entry!("privacy", "storage-maintenance", Privacy, Security, "storage-run", "存储维护", "Storage maintenance", "按留存策略回收本机空间", "Reclaim local space under the retention policy", "清理 cleanup"),
    entry!("privacy", "redaction", Privacy, Security, "deid-toggle", "外发脱敏", "External redaction", "在发给模型之前处理邮件敏感内容", "Process sensitive mail content before sending it to a model", "脱敏 隐私 deidentification gateway"),
    entry!("privacy", "redaction-fallback", Privacy, Security, "deid-degraded", "脱敏降级策略", "Redaction fallback", "选择允许使用的本机脱敏后端", "Choose whether the local fallback may be used", "degraded backend"),
    entry!("privacy", "redaction-url", Privacy, Security, "deid-url", "脱敏服务地址", "Redaction service URL", "配置本机回环服务", "Set the loopback redaction endpoint", "网关 gateway"),
    entry!("privacy", "redaction-timeout", Privacy, Security, "deid-timeout", "脱敏超时", "Redaction timeout", "限制等待本机脱敏的时间", "Limit the wait for local redaction", "秒 seconds"),
    entry!("privacy", "redaction-token", Privacy, Security, "deid-token", "脱敏服务令牌", "Redaction token", "为本机脱敏网关设置凭据", "Set the credential for the local redaction gateway", "API key token"),
    entry!("ai", "enabled", Ai, Ai, "llm-enabled", "启用 AI", "Enable AI", "控制常规模型可用性", "Control availability of the general model", "总开关 模型 LLM"),
    entry!("ai", "external-access", Ai, Ai, "llm-consent", "允许 AI 外发", "Allow AI external access", "授权将任务所需的内容发送给模型服务", "Authorize sending task inputs to the model provider", "外发 隐私 Jev 判别 consent outbound classification"),
    entry!("ai", "model-url", Ai, Ai, "llm-url", "模型服务地址", "Model service URL", "指定常规模型服务的 API 地址", "Set the general model’s API endpoint", "服务地址 端点 provider base URL"),
    entry!("ai", "model", Ai, Ai, "llm-model", "模型", "Model", "选择用于摘要等功能的模型", "Choose the model used for summaries and related tasks", "LLM 模型名称"),
    entry!("ai", "model-key", Ai, Ai, "llm-key", "模型 API 密钥", "Model API key", "为模型服务配置凭据", "Set the model provider credential", "令牌 token credential"),
    entry!("ai", "max-tokens", Ai, Ai, "llm-max", "模型输出上限", "Max tokens", "限制模型输出的长度", "Limit model output length", "token 性能 performance"),
    entry!("ai", "temperature", Ai, Ai, "llm-temp", "模型温度", "Temperature", "控制模型采样的随机程度", "Control sampling variation", "采样 sampling"),
    entry!("ai", "model-timeout", Ai, Ai, "llm-timeout", "模型请求超时", "Model timeout", "限制单次模型请求的等待时间", "Limit the wait for a model request", "秒 seconds"),
    entry!("ai", "input-limit", Ai, Ai, "llm-chars", "单封输入上限", "Message input limit", "限制每次传给模型的邮件字符数", "Limit how much message text the model receives", "字符 characters"),
    entry!("ai", "triage-body", Ai, Ai, "triage-auto-body", "自动下载正文", "Prefetch message bodies", "为后台分诊准备新邮件正文", "Prepare new message bodies for background triage", "分诊 下载 download"),
    entry!("ai", "triage-summary", Ai, Ai, "triage-auto-summary", "自动摘要", "Automatic summaries", "为新邮件生成摘要", "Generate summaries for new mail", "分诊 总结 summary"),
    entry!("ai", "triage-days", Ai, Ai, "triage-days", "分诊回溯范围", "Triage history", "限制分诊读取的历史天数", "Limit how far back triage looks", "天数 days"),
    entry!("ai", "triage-downloads", Ai, Ai, "triage-body", "正文下载并发", "Body download concurrency", "限制后台并行下载正文数", "Limit parallel body downloads", "并发 parallel"),
    entry!("ai", "triage-concurrency", Ai, Ai, "triage-llm", "分诊模型并发", "Triage model concurrency", "限制同时进行的模型请求", "Limit concurrent model requests", "并发 parallel"),
    entry!("ai", "cleanup-threshold", Ai, Ai, "triage-threshold", "清理候选阈值", "Cleanup threshold", "设置进入清理候选的分数条件", "Set the score condition for cleanup candidates", "分数 score"),
    entry!("ai", "jev-enabled", Ai, Ai, "jev-enable", "启用 Jev", "Enable Jev", "控制判别模型可用性", "Control availability of the decision model", "判别 分类 classification"),
    entry!("ai", "jev-endpoint", Ai, Ai, "jev-url", "Jev 服务地址", "Jev service URL", "配置模型服务的请求地址", "Set the decision model endpoint", "判别 provider endpoint"),
    entry!("ai", "jev-model", Ai, Ai, "jev-model", "Jev 模型", "Jev model", "选择用于判别的模型", "Choose the model for classification", "判别 model classification"),
    entry!("ai", "jev-protocol", Ai, Ai, "jev-protocol", "Jev 协议", "Jev protocol", "选择模型服务的通信协议", "Choose the provider protocol", "判别 protocol"),
    entry!("ai", "jev-emulation", Ai, Ai, "jev-emulator", "Jev 模拟模型", "Jev emulation model", "配置模拟判别任务的模型", "Set the model that emulates classification", "判别 emulator"),
    entry!("ai", "jev-timeout", Ai, Ai, "jev-timeout", "Jev 超时", "Jev timeout", "限制判别请求的等待时间", "Limit the wait for classification requests", "判别 seconds"),
    entry!("ai", "jev-input-limit", Ai, Ai, "jev-chars", "Jev 字符上限", "Jev character limit", "限制判别所用的邮件字符数", "Limit the message text used for classification", "input characters"),
    entry!("ai", "jev-batch", Ai, Ai, "jev-batch", "Jev 批次大小", "Jev batch size", "设置每次判别的邮件量", "Choose how many messages a batch contains", "判别 batch"),
    entry!("ai", "jev-concurrency", Ai, Ai, "jev-concurrency", "Jev 并发", "Jev concurrency", "限制同时运行的判别请求", "Limit concurrent classification requests", "判别 parallel"),
    entry!("ai", "jev-key", Ai, Ai, "jev-key", "Jev API 密钥", "Jev API key", "管理判别模型的访问凭据", "Set the decision model credential", "token credential"),
    entry!("ai", "jev-limit", Ai, Ai, "jev-limit", "Jev 每轮上限", "Jev run limit", "限制每轮处理的邮件量", "Limit messages processed per run", "批次 batch"),
    entry!("ai", "jev-interval", Ai, Ai, "jev-interval", "Jev 运行间隔", "Jev run interval", "设置后台判别运行的频率", "Set how often background classification runs", "秒 seconds"),
    entry!("advanced", "agents", Advanced, Agents, "agent-toggle", "本机 Agent 接口", "Local Agent API", "管理本机回环接口与授权", "Manage the local loopback API and authorization", "端口 令牌 loopback port token"),
    entry!("advanced", "skill-directory", Advanced, Agents, "agents-directory", "技能目录", "Skill directory", "添加供 Agent 使用的本机目录", "Add a local directory of Agent skills", "路径 安装 directory"),
    entry!("advanced", "tempmail-endpoint", Advanced, TempMail, "tempmail-worker", "临时邮箱服务地址", "Temporary mail service URL", "连接临时邮箱服务器", "Connect to the temporary mail server", "Worker 服务 endpoint"),
    entry!("advanced", "tempmail-domain", Advanced, TempMail, "tempmail-domain", "临时邮箱默认域名", "Temporary mail default domain", "设置用于新地址的邮件域名", "Choose the domain for new addresses", "默认域 default"),
    entry!("advanced", "tempmail-token", Advanced, TempMail, "tempmail-secret", "临时邮箱管理员凭据", "Temporary mail admin credential", "连接需要管理权限的服务", "Authenticate to the temporary mail management service", "token secret"),
    entry!("advanced", "tempmail-admin", Advanced, TempMail, "tempmail-global", "管理收件箱", "Management inbox", "手动只读浏览全局临时邮箱", "Browse global temporary mail manually in read-only mode", "只读 权限 admin read-only"),
    entry!("advanced", "startup", Advanced, Agents, "startup-toggle", "Windows 开机启动", "Windows startup", "控制登录 Windows 后是否启动 Mailbox", "Choose whether Mailbox starts at Windows sign-in", "登记 autostart startup"),
    entry!("advanced", "background", Advanced, Agents, "runtime-refresh", "后台运行状态", "Background activity", "检查后台任务与连接", "Check background workers and connections", "诊断 运行状态 runtime diagnostics"),
    entry!("advanced", "mail-activity", Advanced, Stats, "stats-refresh", "邮件活动", "Mail activity", "查看邮件趋势和收件统计", "Review mail trends and inbound statistics", "统计 热力图 发件人 域名 statistics heatmap"),
    entry!("advanced", "unsubscribe", Advanced, Unsubscribe, "unsub-keywords", "退订排除关键词", "Unsubscribe exclusions", "设置退订扫描忽略的关键词", "Choose keywords excluded from unsubscribe scans", "退订 扫描 unsubscribe candidate scan exclusions"),
];

/// 双语搜索具体设置。完全匹配的名称优先，空查询返回完整目录。
#[must_use]
pub fn search_settings(query: &str) -> Vec<&'static SettingEntry> {
    let query = query.trim();
    let mut matches: Vec<_> = SETTINGS
        .iter()
        .filter(|entry| {
            query.is_empty()
                || super::logic::matches_terms(
                    query,
                    &[
                        entry.id,
                        entry.zh,
                        entry.en,
                        entry.zh_purpose,
                        entry.en_purpose,
                        entry.keywords,
                    ],
                )
        })
        .collect();
    matches.sort_by_key(|entry| !(entry.zh == query || entry.en.eq_ignore_ascii_case(query)));
    matches
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stable_settings_targets_are_unique_and_searchable_in_both_languages() {
        let mut ids = std::collections::HashSet::new();
        let mut anchors = std::collections::HashSet::new();
        for item in search_settings("") {
            assert!(ids.insert(item.id), "duplicate {}", item.id);
            assert!(anchors.insert(item.anchor), "shared anchor {}", item.anchor);
            assert_eq!(item.id.split('.').count(), 3);
            assert!(search_settings(item.zh).iter().any(|hit| hit.id == item.id));
            assert!(search_settings(item.en).iter().any(|hit| hit.id == item.id));
        }
        assert_eq!(search_settings("正文配额")[0].anchor, "storage-limit");
        assert_eq!(
            search_settings("body cache quota")[0].anchor,
            "storage-limit"
        );
        assert!(search_settings("no-such-setting-9f604a").is_empty());
    }
}

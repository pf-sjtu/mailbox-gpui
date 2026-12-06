//! 开发构建的原生窗口采集入口。

mod audit;
mod b1;
mod b2;
mod b3;
mod b4;
mod find;
mod fixtures;
mod polish;
mod rows;
mod window;

pub(crate) use audit::record_dropdown_focus;
pub(crate) use polish::{
    measure_target as measure_polish_target, record_target as record_polish_target,
};
pub(crate) use rows::row_target;
pub(crate) use window::{control_target, record_quote_focus};

use crate::{
    i18n::Locale,
    views::{SettingsTab, WorkspaceRoute},
};
use mailbox_core::AppPaths;
use std::{
    env,
    error::Error,
    ffi::OsString,
    fs,
    io::{self, Write},
    path::PathBuf,
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
};
use uuid::Uuid;

const PROFILE_TOKEN: &str = "MAILBOX_UI_PROFILE_TOKEN";
const MARKER: &str = ".mailbox-ui-fixture";
const CONTRACT_EXIT: &str = "MAILBOX_UI_CONTRACT_EXIT";

#[derive(Clone, Copy, Eq, PartialEq)]
enum View {
    List,
    Reader(Uuid),
    Hover,
    StarredHover,
    RowFocus,
    RowOpen,
    KeyboardInput,
    CategoryMore,
    Tooltip,
    ReaderMore,
    ReaderFind,
    ReaderFindNext,
    ReaderFindLine,
    ReaderFindQuote,
    ReaderFindQuoteExpand,
    MinReaderFind,
    PlainQuoteService,
    QuoteKeyboard,
    Compose,
    ComposeAccount,
    ComposeEmpty,
    AccountMore,
    Workspace(WorkspaceRoute),
    Contract(crate::views::harness_contracts::Contract),
}

#[derive(Clone, Copy)]
struct Scenario {
    id: &'static str,
    width: u16,
    height: u16,
    dark: bool,
    compact: bool,
    locale: Locale,
    view: View,
}

impl Scenario {
    #[allow(clippy::too_many_lines, reason = "固定的采集场景与对应视图逐项列出")]
    fn parse(id: &str) -> Option<Self> {
        let (id, view) = match id {
            "inbox-light" => ("inbox-light", View::Reader(fixtures::MARKETING)),
            "light-titlebar" => ("light-titlebar", View::Reader(fixtures::MARKETING)),
            "inbox-dark" => ("inbox-dark", View::Reader(fixtures::MARKETING)),
            "inbox-compact" => ("inbox-compact", View::List),
            "reader-plain" => ("reader-plain", View::Reader(fixtures::PLAIN_MAIL)),
            "reader-remote-blocked" => ("reader-remote-blocked", View::Reader(fixtures::REMOTE)),
            "min-reader" => ("min-reader", View::Reader(fixtures::REMOTE)),
            "min-reader-find" => ("min-reader-find", View::MinReaderFind),
            "plain-quote-service" => ("plain-quote-service", View::PlainQuoteService),
            "starred-hover" => ("starred-hover", View::StarredHover),
            "starred-hover-tooltip" => ("starred-hover-tooltip", View::StarredHover),
            "starred-hover-narrow" => ("starred-hover-narrow", View::StarredHover),
            "row-focus" => ("row-focus", View::RowFocus),
            "row-open" => ("row-open", View::RowOpen),
            "keyboard-input" => ("keyboard-input", View::KeyboardInput),
            "min-compose" => ("min-compose", View::Compose),
            "compose-empty" => ("compose-empty", View::ComposeEmpty),
            "narrow-compose-account" => ("narrow-compose-account", View::ComposeAccount),
            "list-hover" => ("list-hover", View::Hover),
            "list-hover-narrow" => ("list-hover-narrow", View::Hover),
            "compose" => ("compose", View::Compose),
            "compose-dark" => ("compose-dark", View::Compose),
            "compose-account" => ("compose-account", View::ComposeAccount),
            "min-compose-account" => ("min-compose-account", View::ComposeAccount),
            "settings-accounts" => (
                "settings-accounts",
                View::Workspace(WorkspaceRoute::Settings(SettingsTab::Accounts)),
            ),
            "settings-accounts-480" => (
                "settings-accounts-480",
                View::Workspace(WorkspaceRoute::Settings(SettingsTab::Accounts)),
            ),
            "settings-accounts-480-more" => ("settings-accounts-480-more", View::AccountMore),
            "settings-appearance" => (
                "settings-appearance",
                View::Workspace(WorkspaceRoute::Settings(SettingsTab::Appearance)),
            ),
            "workspace-ai" => ("workspace-ai", View::Workspace(WorkspaceRoute::AiCenter)),
            "workspace-rules-empty" => (
                "workspace-rules-empty",
                View::Workspace(WorkspaceRoute::Rules),
            ),
            "workspace-rules" => ("workspace-rules", View::Workspace(WorkspaceRoute::Rules)),
            "workspace-rules-480" => (
                "workspace-rules-480",
                View::Workspace(WorkspaceRoute::Rules),
            ),
            "narrow" => ("narrow", View::List),
            "en-US" => ("en-US", View::Reader(fixtures::MARKETING)),
            "en-US-1024" => ("en-US-1024", View::Reader(fixtures::MARKETING)),
            "en-US-1024-more" => ("en-US-1024-more", View::CategoryMore),
            "reader-more" => ("reader-more", View::ReaderMore),
            "reader-find" => ("reader-find", View::ReaderFind),
            "reader-find-next" => ("reader-find-next", View::ReaderFindNext),
            "reader-find-line" => ("reader-find-line", View::ReaderFindLine),
            "reader-find-quote" => ("reader-find-quote", View::ReaderFindQuote),
            "reader-find-quote-480" => ("reader-find-quote-480", View::ReaderFindQuote),
            "reader-find-quote-expand" => ("reader-find-quote-expand", View::ReaderFindQuoteExpand),
            "reader-find-quote-expand-480" => {
                ("reader-find-quote-expand-480", View::ReaderFindQuoteExpand)
            }
            "reader-quote-keyboard" => ("reader-quote-keyboard", View::QuoteKeyboard),
            "tooltip" => ("tooltip", View::Tooltip),
            "resp-1024" => ("resp-1024", View::Reader(fixtures::MARKETING)),
            "resp-1280" => ("resp-1280", View::Reader(fixtures::MARKETING)),
            "resp-1920" => ("resp-1920", View::Reader(fixtures::MARKETING)),
            "resp-reader-narrow" => ("resp-reader-narrow", View::Reader(fixtures::MARKETING)),
            "resp-1024-settings" => (
                "resp-1024-settings",
                View::Workspace(WorkspaceRoute::Settings(SettingsTab::Accounts)),
            ),
            "resp-1280-settings" => (
                "resp-1280-settings",
                View::Workspace(WorkspaceRoute::Settings(SettingsTab::Accounts)),
            ),
            "resp-1920-settings" => (
                "resp-1920-settings",
                View::Workspace(WorkspaceRoute::Settings(SettingsTab::Accounts)),
            ),
            "reader-charset" => ("reader-charset", View::Reader(fixtures::CHARSET_MAIL)),
            "reader-charset-dark" => ("reader-charset-dark", View::Reader(fixtures::CHARSET_MAIL)),
            "reader-charset-refetch" => (
                "reader-charset-refetch",
                View::Reader(fixtures::CHARSET_MAIL),
            ),
            _ => polish::scene(id)
                .or_else(|| workspace_contract(id))
                .or_else(|| {
                    crate::views::harness_contracts::Contract::from_scenario(id)
                        .map(|(name, contract)| (name, View::Contract(contract)))
                })
                .or_else(|| audit::scene(id))
                .or_else(|| b1::scene(id))
                .or_else(|| b3::scene(id))
                .or_else(|| b2::scene(id))
                .or_else(|| b4::scene(id))?,
        };
        let (width, height) = scenario_size(id);
        Some(Self {
            id,
            width,
            height,
            view,
            dark: id.ends_with("-dark") || id == "light-titlebar",
            compact: id == "inbox-compact",
            locale: if id.starts_with("en-US") {
                Locale::EnUs
            } else {
                Locale::ZhCn
            },
        })
    }
}

fn workspace_contract(id: &str) -> Option<(&'static str, View)> {
    use WorkspaceRoute::Settings;

    [
        ("workspace-contacts", WorkspaceRoute::Contacts),
        ("workspace-tasks", WorkspaceRoute::Tasks),
        ("workspace-tempmail", WorkspaceRoute::TempMail),
        ("settings-sync", Settings(SettingsTab::Sync)),
        (
            "settings-notifications",
            Settings(SettingsTab::Notifications),
        ),
        ("settings-signatures", Settings(SettingsTab::Signatures)),
        ("settings-security", Settings(SettingsTab::Security)),
        ("settings-ai", Settings(SettingsTab::Ai)),
        ("settings-agents", Settings(SettingsTab::Agents)),
        ("agent-confirm", Settings(SettingsTab::Agents)),
        ("settings-tempmail", Settings(SettingsTab::TempMail)),
        ("settings-stats", Settings(SettingsTab::Stats)),
        ("settings-unsubscribe", Settings(SettingsTab::Unsubscribe)),
    ]
    .into_iter()
    .find(|(name, _)| *name == id)
    .map(|(name, route)| (name, View::Workspace(route)))
}

fn scenario_size(id: &str) -> (u16, u16) {
    if id.starts_with("b2-") && id.ends_with("-dark") {
        return (480, 700);
    }
    if id.starts_with("b3-") && id.ends_with("-dark") {
        return (480, 420);
    }
    match id.trim_end_matches("-dark") {
        "narrow"
        | "narrow-compose-account"
        | "starred-hover-narrow"
        | "starred-hover-tooltip"
        | "list-hover-narrow" => (820, 900),
        "min-reader"
        | "min-reader-find"
        | "min-compose"
        | "min-compose-account"
        | "row-focus"
        | "row-open"
        | "reader-find-line"
        | "reader-find-quote-480"
        | "reader-find-quote-expand-480"
        | "settings-accounts-480"
        | "settings-accounts-480-more"
        | "workspace-rules-480"
        | "menu-row-edge"
        | "menu-row-edge-last"
        | "reader-compact-480"
        | "reader-compact-480-attachments"
        | "en-US-empty-trash-partial-details"
        | "reader-selection-short"
        | "quick-filters-480"
        | "sort-control-480"
        | "search-sorted-480"
        | "outbox-480" => (480, 420),
        "search-help-480" | "move-four-batches" => (480, 700),
        "resp-1024" | "resp-1024-settings" | "en-US-1024" | "en-US-1024-more"
        | "quick-filters-1024" => (1024, 768),
        "reader-compact-1024" => (1024, 600),
        "resp-1280" | "resp-1280-settings" => (1280, 800),
        "resp-1920" | "resp-1920-settings" => (1920, 1080),
        "resp-reader-narrow" | "reader-more" => (1100, 800),
        _ => (1440, 900),
    }
}

struct TempProfile(PathBuf);

impl Drop for TempProfile {
    fn drop(&mut self) {
        // 只回收由本进程通过 create_dir 独占创建的临时目录。
        if let Err(error) = fs::remove_dir_all(&self.0) {
            eprintln!("UI_PROFILE_CLEANUP {error}");
        }
    }
}

/// 为指定场景启动独立的本地夹具窗口，返回命令行退出码。
#[must_use]
pub fn run_ui_scenario(args: &[OsString]) -> i32 {
    let (id, size) = match args {
        [flag, id] if flag == "--ui-scenario" => (id, None),
        [flag, id, size_flag, size] if flag == "--ui-scenario" && size_flag == "--ui-size" => {
            (id, Some(size))
        }
        _ => {
            eprintln!("用法: mailbox-app --ui-scenario <id> [--ui-size WxH]");
            return 2;
        }
    };
    let Some(mut scenario) = id.to_str().and_then(Scenario::parse) else {
        eprintln!("未知 UI 采集场景");
        return 2;
    };
    if let Some(size) = size {
        let Some((width, height)) = size.to_str().and_then(parse_size) else {
            eprintln!("UI 尺寸需为 WxH，宽高均为正整数");
            return 2;
        };
        (scenario.width, scenario.height) = (width, height);
    }
    match run(scenario) {
        Ok(code) => code,
        Err(error) => {
            eprintln!("UI_ERROR {error}");
            1
        }
    }
}

fn parse_size(size: &str) -> Option<(u16, u16)> {
    let (width, height) = size.split_once(['x', 'X'])?;
    let width = width.parse::<u16>().ok()?;
    let height = height.parse::<u16>().ok()?;
    (width > 0 && height > 0).then_some((width, height))
}

fn run(scenario: Scenario) -> Result<i32, Box<dyn Error>> {
    if let Some(raw) = env::var_os(PROFILE_TOKEN) {
        let token = raw
            .to_str()
            .ok_or("临时资料目录令牌无效")?
            .parse::<Uuid>()?;
        let root = env::temp_dir().canonicalize()?;
        if root.file_name().and_then(|name| name.to_str()) != Some(&profile_name(token))
            || fs::read_to_string(root.join(MARKER))? != token.to_string()
            || fs::read_dir(&root)?.count() != 1
            || AppPaths::default_paths()?.config_dir() != root.join(".config").join("mailbox")
        {
            return Err("采集进程未获得全新的临时资料目录".into());
        }
        mailbox_service::ui_harness::AppSecretStore::install()?;
        fixtures::seed(&AppPaths::default_paths()?, scenario)?;
        return window::run(scenario);
    }

    // Rust 入口禁用 unsafe，子进程环境在创建时设置，早于任何线程或用户路径解析。
    let token = Uuid::new_v4();
    let root = env::temp_dir().canonicalize()?.join(profile_name(token));
    fs::create_dir(&root)?;
    let profile = TempProfile(root);
    fs::write(profile.0.join(MARKER), token.to_string())?;
    let size = format!("{}x{}", scenario.width, scenario.height);
    let mut child = Command::new(env::current_exe()?)
        .args(["--ui-scenario", scenario.id, "--ui-size", &size])
        .env(PROFILE_TOKEN, token.to_string())
        .env("USERPROFILE", &profile.0)
        .env("HOME", &profile.0)
        .env("TEMP", &profile.0)
        .env("TMP", &profile.0)
        .stdin(Stdio::null())
        .spawn()?;
    let signal = (|| -> io::Result<()> {
        let mut stdout = io::stdout().lock();
        writeln!(stdout, "UI_PID {}", child.id())?;
        stdout.flush()
    })();
    if let Err(error) = signal {
        if env::var_os("MAILBOX_UI_AUDIT_EXIT").is_none() {
            let _ = child.kill();
        }
        let _ = child.wait();
        return Err(error.into());
    }
    if env::var_os(CONTRACT_EXIT).is_some() {
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            if let Some(status) = child.try_wait()? {
                return Ok(status.code().unwrap_or(1));
            }
            if Instant::now() >= deadline {
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!("{} 夹具子进程在 30 秒内未退出", scenario.id).into());
            }
            thread::sleep(Duration::from_millis(25));
        }
    }
    Ok(child.wait()?.code().unwrap_or(1))
}

fn profile_name(token: Uuid) -> String {
    format!("mailbox-ui-{}", token.simple())
}

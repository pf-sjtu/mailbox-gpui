//! Windows ARM64 原生界面合约，使用独立 `SQLite` 资料和 GPUI 窗口内部事件。
#![cfg(all(windows, feature = "ui-harness"))]

use std::{os::windows::process::CommandExt, process::Command};

#[test]
fn isolated_native_workspace_and_input_contracts() {
    // 一次只打开一个不激活的窗口。实例与夹具目录由采集入口创建和回收。
    for scenario in [
        "keyboard-input",
        "inbox-light",
        "inbox-dark",
        "inbox-compact",
        "light-titlebar",
        "reader-remote-blocked",
        "reader-more",
        "reader-find-line",
        "reader-find-next",
        "reader-find-quote-expand-480",
        "reader-quote-keyboard",
        "plain-quote-service",
        "row-focus",
        "row-open",
        "starred-hover-tooltip",
        "compose",
        "compose-account",
        "min-compose-account",
        "en-US-1024-more",
        "workspace-rules",
        "workspace-rules-empty",
        "workspace-contacts",
        "workspace-tasks",
        "workspace-tempmail",
        "workspace-ai",
        "settings-accounts-480-more",
        "settings-appearance",
        "settings-sync",
        "settings-notifications",
        "settings-signatures",
        "settings-security",
        "settings-ai",
        "settings-tempmail",
        "settings-stats",
        "settings-unsubscribe",
        "contract-mail-writes",
        "contract-compose-recovery",
        "contract-account-setup",
        "contract-rule-and-cleanup",
    ] {
        let output = Command::new(env!("CARGO_BIN_EXE_mailbox-app"))
            .args(["--ui-scenario", scenario])
            .env("MAILBOX_UI_CONTRACT_EXIT", "1")
            .creation_flags(0x0800_0000) // CREATE_NO_WINDOW
            .output()
            .unwrap_or_else(|error| panic!("{scenario}: {error}"));
        let stdout = String::from_utf8_lossy(&output.stdout);
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(output.status.success(), "{scenario}: {stdout}\n{stderr}");
        let isolation = stdout
            .lines()
            .find_map(|line| line.strip_prefix("UI_ISOLATION "))
            .unwrap_or_else(|| panic!("{scenario}: {stdout}\n{stderr}"));
        let isolation: serde_json::Value = serde_json::from_str(isolation).unwrap();
        assert_eq!(isolation["isolated_profile"], true, "{scenario}");
        assert_eq!(isolation["credential_backend"], "memory", "{scenario}");
        assert!(
            isolation["memory_secret_operations"].as_u64().unwrap() > 0,
            "{scenario}"
        );
        assert_eq!(isolation["network_denied"], true, "{scenario}");
        assert!(stdout.lines().any(|line| line == "UI_READY"), "{scenario}");
        assert!(
            !stderr.contains("UI_PROFILE_CLEANUP"),
            "{scenario}: {stderr}"
        );
        eprintln!("UI_CONTRACT_OK {scenario}");
    }
}

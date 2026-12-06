//! 真实回环监听和 CLI 子进程的隔离验收。

use mailbox_core::{AppConfig, AppPaths};
use mailbox_service::{agent_api::Listener, platform::AppHost};
use serde_json::{Value, json};
use std::{
    path::Path,
    process::{Command, Output},
};

fn cli(home: &Path, args: &[&str]) -> (i32, Value) {
    let Output {
        status,
        stdout,
        stderr,
    } = Command::new(env!("CARGO_BIN_EXE_mailbox-agent"))
        .env("USERPROFILE", home)
        .args(args)
        .output()
        .unwrap();
    assert!(stderr.is_empty(), "{}", String::from_utf8_lossy(&stderr));
    (
        status.code().unwrap(),
        serde_json::from_slice(&stdout).unwrap(),
    )
}

#[tokio::test(flavor = "multi_thread")]
async fn real_listener_and_cli_observe_http_boundaries() {
    let home = tempfile::tempdir().unwrap();
    let paths = AppPaths::from_home_dir(home.path());
    assert_eq!(cli(home.path(), &["status"]).0, 3);
    let listener = Listener::start(paths.clone(), AppHost::headless(), true).unwrap();
    let endpoint_file = paths.config_dir().join("agent-api.json");
    let mut endpoint: Value =
        serde_json::from_slice(&std::fs::read(&endpoint_file).unwrap()).unwrap();
    assert_eq!(
        cli(home.path(), &["status"]),
        (0, json!({"ok":true,"version":1}))
    );
    let (code, response) = cli(home.path(), &["methods"]);
    assert_eq!(code, 0, "{response}");
    assert!(
        response["data"]
            .as_array()
            .unwrap()
            .iter()
            .any(|row| row["method"] == "messages.send")
    );
    let (_, response) = cli(home.path(), &["call", "missing"]);
    assert_eq!(response["error"]["code"], "METHOD_NOT_FOUND");
    let (_, response) = cli(home.path(), &["sync"]);
    assert_eq!(response["error"]["code"], "OBSERVE_ONLY");
    let mut config = AppConfig::load_from_paths(&paths).unwrap();
    config.app_lock.enabled = true;
    config.save_to_paths(&paths).unwrap();
    assert_eq!(cli(home.path(), &["status"]).0, 0);
    assert_eq!(cli(home.path(), &["methods"]).0, 7);
    config.app_lock.enabled = false;
    config.save_to_paths(&paths).unwrap();
    listener.rotate().unwrap();
    assert_eq!(cli(home.path(), &["methods"]).0, 0);
    std::fs::write(&endpoint_file, serde_json::to_vec(&endpoint).unwrap()).unwrap();
    // 对端无法证明持有该令牌：CLI 不发送令牌，按端点失效处理。
    assert_eq!(cli(home.path(), &["methods"]).0, 3);
    let http = reqwest::Client::builder().no_proxy().build().unwrap();
    let url = format!("http://127.0.0.1:{}/v1/health", endpoint["port"]);
    for (key, value) in [
        ("Origin", "null"),
        ("Host", "rebind.example"),
        ("Origin", ""),
    ] {
        let response = http.get(&url).header(key, value).send().await.unwrap();
        assert_eq!(response.status(), 403);
        assert_eq!(
            response.json::<Value>().await.unwrap()["error"]["code"],
            "FORBIDDEN_ORIGIN"
        );
    }
    endpoint["token"] = json!("wrong");
    std::fs::write(&endpoint_file, serde_json::to_vec(&endpoint).unwrap()).unwrap();
    // 对端无法证明持有该令牌：CLI 不发送令牌，按端点失效处理。
    assert_eq!(cli(home.path(), &["methods"]).0, 3);
    drop(listener);
    assert!(!endpoint_file.exists());
    assert_eq!(cli(home.path(), &["status"]).0, 3);
}

#[tokio::test(flavor = "multi_thread")]
async fn b5b_utf8_file_params_reach_read_only_loopback_and_invalid_json_is_rejected() {
    let home = tempfile::tempdir().unwrap();
    let paths = AppPaths::from_home_dir(home.path());
    let _listener = Listener::start(paths, AppHost::headless(), true).unwrap();
    let params = home.path().join("查询.json");
    std::fs::write(&params, "\u{feff}{}").unwrap();
    let reference = format!("@{}", params.display());
    let (code, response) = cli(home.path(), &["methods", "--params", &reference]);
    assert_eq!(code, 0, "{response}");
    assert_eq!(response["ok"], true);
    assert!(
        response["data"]
            .as_array()
            .unwrap()
            .iter()
            .any(|item| item["method"] == "accounts.list")
    );

    for body in ["[]", "{"] {
        std::fs::write(&params, body).unwrap();
        let (code, response) = cli(home.path(), &["methods", &reference]);
        assert_eq!(code, 2, "{response}");
        assert_eq!(response["error"]["code"], "USAGE");
    }
}

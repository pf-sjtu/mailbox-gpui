//! Mailbox 的本机 Agent 命令行工具。
use reqwest::blocking::Client;
use serde::Deserialize;
use serde_json::{Value, json};
use std::{ffi::OsString, io::Write as _, path::PathBuf, time::Duration};

const HELP: &str = "mailbox-agent call <method> [--params JSON|--params-file PATH] | status | methods | accounts | folders | list | search | read | thread | mark | move | archive | label | delete | draft [list|save] | send | sync | save-attachment";

#[derive(Deserialize)]
struct Endpoint {
    version: u32,
    port: u16,
    token: String,
}

type Reply = (u8, Value);

fn error(exit: u8, code: &str, message: &str) -> Reply {
    (
        exit,
        json!({"ok":false,"error":{"code":code,"message":message}}),
    )
}

fn unavailable() -> Reply {
    error(
        3,
        "UNAVAILABLE",
        "请打开 Mailbox，并在设置的「AI 接口与 Skill」中启用本机接口。",
    )
}

fn usage(message: &str) -> Reply {
    error(2, "USAGE", &format!("{message}。{HELP}"))
}

fn endpoint_path() -> Option<PathBuf> {
    Some(
        PathBuf::from(std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME"))?)
            .join(".config")
            .join("mailbox")
            .join("agent-api.json"),
    )
}

fn alias(command: &str) -> Option<&'static str> {
    Some(match command {
        "methods" => "methods",
        "accounts" => "accounts.list",
        "folders" => "folders.list",
        "list" => "messages.list",
        "search" => "messages.search",
        "read" => "messages.get",
        "thread" => "messages.thread",
        "mark" => "messages.mark",
        "move" => "messages.move",
        "archive" => "messages.archive",
        "label" => "messages.label",
        "delete" => "messages.delete",
        "draft" => "drafts.list",
        "send" => "messages.send",
        "sync" => "sync.now",
        "save-attachment" => "attachments.save",
        _ => return None,
    })
}

fn read_params(args: &[OsString]) -> Result<Value, Reply> {
    let contents = match args {
        [] => return Ok(json!({})),
        [flag, arg] if flag == "--params-file" => std::fs::read_to_string(arg),
        [flag, arg] if flag == "--params" => {
            let arg = arg.to_str().ok_or_else(|| usage("参数需要 UTF-8 文本"))?;
            return arg.strip_prefix('@').map_or_else(
                || serde_json::from_str(arg).map_err(|_| usage("参数不是有效 JSON")),
                |path| read_params(&["--params-file".into(), path.into()]),
            );
        }
        [arg] => {
            let path = arg
                .to_str()
                .and_then(|arg| arg.strip_prefix('@'))
                .ok_or_else(|| usage("未知参数"))?;
            std::fs::read_to_string(path)
        }
        _ => return Err(usage("请指定一种 JSON 参数来源")),
    }
    .map_err(|_| usage("无法读取参数文件"))?;
    serde_json::from_str(contents.trim_start_matches('\u{feff}'))
        .map_err(|_| usage("参数文件不是有效 JSON"))
}

fn command(args: &[OsString]) -> Result<(&str, Value), Reply> {
    let arg = args
        .first()
        .and_then(|arg| arg.to_str())
        .ok_or_else(|| usage("请选择命令"))?;
    let (method, remaining) = match arg {
        "status" if args.len() == 1 => return Ok(("", Value::Null)),
        "call" => (
            args.get(1)
                .and_then(|arg| arg.to_str())
                .ok_or_else(|| usage("请指定方法"))?,
            &args[2..],
        ),
        "draft"
            if args
                .get(1)
                .is_some_and(|arg| arg == "save" || arg == "list") =>
        {
            (
                if args[1] == "save" {
                    "drafts.save"
                } else {
                    "drafts.list"
                },
                &args[2..],
            )
        }
        _ => (alias(arg).ok_or_else(|| usage("未知命令"))?, &args[1..]),
    };
    let mut params = read_params(remaining)?;
    if !params.is_object() {
        return Err(usage("参数须为 JSON 对象"));
    }
    if arg == "list" && params.get("folderId").is_none() && params.get("unified").is_none() {
        params["unified"] = json!(true);
    }
    Ok((method, params))
}

fn response_exit(response: &Value) -> u8 {
    match (
        response["ok"].as_bool(),
        response["error"]["code"].as_str(),
        response["data"]["status"].as_str(),
    ) {
        (Some(true), _, Some("rejected")) => 5,
        (Some(true), _, Some("timeout")) => 6,
        (Some(true), _, _) => 0,
        (_, Some("INVALID_PARAMS" | "METHOD_NOT_FOUND"), _) => 2,
        (_, Some("UNAUTHORIZED"), _) => 4,
        (_, Some("APP_LOCKED"), _) => 7,
        (_, Some("UNAVAILABLE"), _) => 3,
        _ => 1,
    }
}

fn run(args: &[OsString]) -> Reply {
    match args {
        [arg] if arg == "--version" => {
            return (
                0,
                json!({"name":"mailbox-agent","version":env!("CARGO_PKG_VERSION")}),
            );
        }
        [arg] if arg == "--help" || arg == "-h" => return (0, json!({"usage":HELP})),
        _ => {}
    }
    let (method, params) = match command(args) {
        Ok(command) => command,
        Err(reply) => return reply,
    };
    let Some(endpoint) = endpoint_path()
        .and_then(|path| std::fs::read(path).ok())
        .and_then(|bytes| serde_json::from_slice::<Endpoint>(&bytes).ok())
        .filter(|endpoint| endpoint.version == 1 && endpoint.port != 0)
    else {
        return unavailable();
    };
    let Ok(client) = Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(Duration::from_secs(2))
        .timeout(Duration::from_mins(16))
        .build()
    else {
        return error(1, "CLIENT_ERROR", "无法初始化回环客户端。");
    };
    let base = format!("http://127.0.0.1:{}", endpoint.port);
    let health = match verify_peer(&client, &base, &endpoint.token) {
        Ok(health) => health,
        Err(reply) => return reply,
    };
    if method.is_empty() {
        return (0, health);
    }
    let request = client
        .post(format!("{base}/v1/call"))
        .bearer_auth(endpoint.token)
        .json(&json!({"method":method,"params":params}));
    match request.send() {
        Ok(response) => response.json::<Value>().map_or_else(
            |_| error(1, "INVALID_RESPONSE", "Mailbox 接口返回了无效响应。"),
            |reply| (response_exit(&reply), reply),
        ),
        Err(failure) if failure.is_connect() => unavailable(),
        Err(_) => error(
            1,
            "CONNECTION_LOST",
            "连接中断或等候超时。如涉及发送，请先在 Mailbox 核对结果，或用相同 requestId 重查。",
        ),
    }
}

/// `base64url(sha256(token ":" nonce))`，须与服务端 `token_proof` 一致。
fn token_proof(token: &str, nonce: &str) -> String {
    use base64::Engine as _;
    use sha2::{Digest as _, Sha256};
    base64::engine::general_purpose::URL_SAFE_NO_PAD
        .encode(Sha256::digest(format!("{token}:{nonce}").as_bytes()))
}

/// 发送令牌前确认对端持有同一令牌，避免残留端点文件把令牌交给占用该端口的其他进程。
fn verify_peer(client: &Client, base: &str, token: &str) -> Result<Value, Reply> {
    let nonce = uuid::Uuid::new_v4().simple().to_string();
    let health = client
        .get(format!("{base}/v1/health?nonce={nonce}"))
        .timeout(Duration::from_secs(3))
        .send()
        .map_err(|failure| {
            if failure.is_connect() {
                unavailable()
            } else {
                error(1, "CONNECTION_LOST", "Mailbox 接口无响应。")
            }
        })?
        .json::<Value>()
        .map_err(|_| stale())?;
    if health["ok"] == json!(false) && health["error"]["code"] == "UNAVAILABLE" {
        return Err(unavailable());
    }
    if health["proof"].as_str() != Some(token_proof(token, &nonce).as_str()) {
        return Err(stale());
    }
    Ok(json!({"ok":true,"version":health["version"]}))
}

fn stale() -> Reply {
    error(
        3,
        "UNAVAILABLE",
        "端点文件已过期或端口被其他程序占用。请打开 Mailbox，并在设置的「AI 接口与 Skill」中启用本机接口。",
    )
}

fn main() -> std::process::ExitCode {
    let (code, value) = run(&std::env::args_os().skip(1).collect::<Vec<_>>());
    let mut stdout = std::io::stdout().lock();
    if serde_json::to_writer(&mut stdout, &value).is_err() || stdout.write_all(b"\n").is_err() {
        return 1.into();
    }
    code.into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_utf8_parameter_files_and_preserves_exit_statuses() {
        let directory = tempfile::tempdir().unwrap();
        let file = directory.path().join("草稿.json");
        std::fs::write(&file, "\u{feff}{\"textBody\":\"中文正文\"}").unwrap();
        let args = [
            "draft".into(),
            "save".into(),
            "--params-file".into(),
            file.into(),
        ];
        assert_eq!(
            command(&args).unwrap(),
            ("drafts.save", json!({"textBody":"中文正文"}))
        );
        assert_eq!(command(&["call".into()]).unwrap_err().0, 2);
        assert_eq!(
            command(&["read".into(), "--params".into(), "42".into()])
                .unwrap_err()
                .0,
            2
        );
        assert_eq!(run(&["--version".into()]).0, 0);
        assert_eq!(
            response_exit(&json!({"ok":true,"data":{"status":"rejected"}})),
            5
        );
        assert_eq!(
            response_exit(&json!({"ok":true,"data":{"status":"timeout"}})),
            6
        );
    }
}

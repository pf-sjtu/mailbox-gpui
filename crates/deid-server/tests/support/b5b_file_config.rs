use mailbox_deid_server::{
    config::{Config, TokenSource},
    token::resolve_token,
};
use std::process::Command;

#[test]
fn config_file_paths_resolve_without_requiring_process_credentials() {
    let sandbox = tempfile::tempdir().unwrap();
    let config = sandbox.path().join("service.toml");
    std::fs::write(
        &config,
        concat!(
            "port = 19712\nrequire_npu = false\n",
            "ort_dylib_path = 'fixture/ort/custom.dll'\n",
            "token_source = 'file:fixture/token.txt'\n"
        ),
    )
    .unwrap();
    let parsed = Config::load(&config).unwrap();
    assert_eq!(parsed.port, 19712);
    assert!(!parsed.require_npu);
    assert_eq!(
        parsed.ort_dylib(),
        std::path::Path::new("fixture/ort/custom.dll")
    );
    assert_eq!(
        parsed.qnn_backend(),
        std::path::Path::new("fixture/ort/QnnHtp.dll")
    );
    assert_eq!(
        TokenSource::parse(&parsed.token_source).unwrap(),
        TokenSource::File("fixture/token.txt".into())
    );
    std::fs::write(&config, "port = 'invalid'").unwrap();
    assert!(Config::load(&config).unwrap_err().contains("解析配置"));
}

#[test]
fn token_file_trims_line_endings_and_fails_closed_for_empty_or_missing_data() {
    let sandbox = tempfile::tempdir().unwrap();
    let file = sandbox.path().join("token.txt");
    let source = TokenSource::File(file.clone());
    assert!(
        resolve_token(&source)
            .unwrap_err()
            .contains("读取 token 文件")
    );

    std::fs::write(&file, b"\t\r\n").unwrap();
    assert!(resolve_token(&source).unwrap_err().contains("空字符串"));

    std::fs::write(file, b" fixture-token\r\n").unwrap();
    assert_eq!(resolve_token(&source).unwrap(), "fixture-token");
}

#[test]
fn executable_rejects_missing_npu_and_allows_opted_in_rules_only() {
    let sandbox = tempfile::tempdir().unwrap();
    let config = sandbox.path().join("launch.toml");
    std::fs::write(sandbox.path().join("token.txt"), b"local-fixture-token").unwrap();
    let run = |require_npu| {
        std::fs::write(
            &config,
            format!(
                "bind = '127.0.0.1'\nport = 0\nrequire_npu = {require_npu}\n\
             idle_timeout_secs = 1\ntoken_source = 'file:token.txt'\n"
            ),
        )
        .unwrap();
        Command::new(env!("CARGO_BIN_EXE_deid-server"))
            .current_dir(sandbox.path())
            .arg("--config")
            .arg(&config)
            .env("RUST_LOG", "info")
            // 固定文本日志格式，避免字段名和等号被 ANSI 转义序列分隔。
            .env("NO_COLOR", "1")
            .output()
            .unwrap()
    };
    let strict = run(true);
    assert_eq!(strict.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&strict.stdout).contains("require_npu=true"));
    let permissive = run(false);
    let output = String::from_utf8_lossy(&permissive.stdout);
    assert!(permissive.status.success(), "{output}");
    assert!(output.contains("deid-server 已启动"), "{output}");
    assert!(output.contains("degraded=true"), "{output}");
    assert!(output.contains("npu_active=false"), "{output}");
    assert!(!output.contains("local-fixture-token"));
}

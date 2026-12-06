//! 将 Mailbox 图标嵌入 Windows 可执行文件。

fn main() {
    println!("cargo:rerun-if-changed=app.rc");
    println!("cargo:rerun-if-changed=../service/icons/icon.ico");

    #[cfg(windows)]
    if std::env::var_os("CARGO_CFG_WINDOWS").is_some() {
        embed_resource::compile("app.rc", embed_resource::NONE)
            .manifest_required()
            .expect("Mailbox Windows 图标资源编译失败");
    }

    if std::env::var_os("CARGO_CFG_WINDOWS").is_some()
        && std::env::var_os("CARGO_FEATURE_UI_HARNESS").is_some()
    {
        link_credential_guard();
    }
}

fn link_credential_guard() {
    use std::{env, path::PathBuf, process::Command};

    let source = "src/harness/deny_wincred.c";
    println!("cargo:rerun-if-changed={source}");
    println!("cargo:rerun-if-env-changed=MAILBOX_UI_HARNESS_CLANG");
    let target = env::var("TARGET").expect("Cargo 提供目标平台");
    assert!(
        matches!(
            target.as_str(),
            "aarch64-pc-windows-msvc" | "x86_64-pc-windows-msvc"
        ),
        "采集凭据保护需要 Windows ARM64 或 x64 MSVC 目标"
    );
    let object =
        PathBuf::from(env::var_os("OUT_DIR").expect("Cargo 提供构建目录")).join("deny_wincred.obj");
    let clang = env::var_os("MAILBOX_UI_HARNESS_CLANG").unwrap_or_else(|| "clang".into());
    let status = Command::new(clang)
        .arg(format!("--target={target}"))
        .args(["-std=c23", "-Werror", "-O2", "-c", source, "-o"])
        .arg(&object)
        .status()
        .expect("编译采集凭据保护需要 Clang");
    assert!(status.success(), "采集凭据保护编译失败");
    println!("cargo:rustc-link-arg={}", object.display());
}

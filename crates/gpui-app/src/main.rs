//! Mailbox 进程入口及独立的本地自检。
#![cfg_attr(
    all(windows, not(feature = "debug-console")),
    windows_subsystem = "windows"
)]
#![forbid(unsafe_code)]

mod host;

use mailbox_gpui::{
    actions,
    html_view::{parse_html, safe_preview},
    i18n::{I18n, Locale},
};

fn main() {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let has = |flag: &str| args.iter().any(|arg| arg == flag);
    if has("--ui-scenario") || has("--ui-size") {
        #[cfg(feature = "ui-harness")]
        {
            let code = mailbox_gpui::run_ui_scenario(&args);
            if code != 0 {
                std::process::exit(code);
            }
            // Windows LLVM 运行时在 main 正常返回时写出子进程覆盖率。
            return;
        }
        #[cfg(not(feature = "ui-harness"))]
        std::process::exit(2);
    }
    if cfg!(feature = "ui-harness") {
        std::process::exit(2);
    }
    if has("--self-test") {
        std::process::exit(i32::from(!self_test()));
    }
    if let Some(code) = mailbox_service::run_cli_mode_if_requested() {
        std::process::exit(code);
    }
    let activation = match mailbox_service::acquire_single_instance_for_gui() {
        Ok(Some(activation)) => activation,
        Ok(None) => return,
        Err(error) => {
            eprintln!("{error}");
            std::process::exit(1);
        }
    };
    let Ok(runtime) = tokio::runtime::Runtime::new() else {
        std::process::exit(1);
    };
    let locale = if has("--lang=en-US") {
        Locale::EnUs
    } else {
        Locale::ZhCn
    };
    let (_guard, notification) = activation;
    host::run(
        &runtime,
        I18n::new(locale),
        notification.is_none() && mailbox_service::tray::should_defer_initial_webview(),
        has("--observe-runtime"),
    );
}

fn self_test() -> bool {
    let html = r#"<p><a href="https://example.org/help">Guide</a></p><table><tr><td>Mailbox</td></tr></table><img src="https://pixel.example/p.png">"#;
    let doc = parse_html(html);
    let structural =
        doc.blocked_remote_images() == 1 && doc.has_complex_layout() && doc.links().count() == 1;
    if !structural || mailbox_gpui::i18n::keys().len() < 400 || actions::SHORTCUTS.len() != 23 {
        return false;
    }
    let Ok(path) = safe_preview::export_safe_browser_preview(html, "Mailbox self-test") else {
        return false;
    };
    let checked = std::fs::read_to_string(&path)
        .is_ok_and(|data| data.contains("default-src 'none'") && !data.contains("pixel.example"));
    let cleaned = safe_preview::cleanup_safe_previews().is_ok();
    checked && cleaned && !path.exists()
}

//! 检查本地 OAuth 配置是否存在客户端 ID。

use mailbox_core::config::{AppConfig, AppPaths};
fn main() {
    let paths = AppPaths::from_config_dir(
        std::env::var("MAILBOX_LIVE_DATA_DIR").expect("请设置 MAILBOX_LIVE_DATA_DIR"),
    );
    let c = AppConfig::load_from_paths(&paths).expect("读取 OAuth 配置");
    println!(
        "ms_client_set={}",
        c.oauth
            .microsoft_client_id
            .as_ref()
            .is_some_and(|s| !s.is_empty())
    );
    println!(
        "google_client_set={}",
        c.oauth
            .google_client_id
            .as_ref()
            .is_some_and(|s| !s.is_empty())
    );
}

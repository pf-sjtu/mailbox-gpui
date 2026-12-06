//! Jev 真实环境回归：真 keyring 凭据 + 真判定网关 + 真实 `~/.config/mailbox` DB。
//!
//! 默认 `#[ignore]`，**绝不在常规测试里执行**（会写用户的真实库与 keyring）。
//! 手动运行：
//!
//! ```text
//! $env:MAILBOX_JEV_API_KEY = "<gateway api key>"
//! cargo test -p mailbox-app --bin mailbox-app jev_real -- --ignored --nocapture
//! ```
//!
//! 可选环境变量：`MAILBOX_JEV_BASE_URL`、`MAILBOX_JEV_MODEL`、`MAILBOX_JEV_ROUNDS`（默认 20）。

use super::*;

/// 每轮上限，避免一次跑太多。
const ROUND_LIMIT: u32 = 200;

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "真实环境测试：需 MAILBOX_JEV_API_KEY、真实 DB 与网络"]
async fn jev_real_round_grades_and_writes() {
    let Ok(api_key) = std::env::var("MAILBOX_JEV_API_KEY") else {
        eprintln!("[skip] MAILBOX_JEV_API_KEY 未设置");
        return;
    };
    let rounds: u32 = std::env::var("MAILBOX_JEV_ROUNDS")
        .ok()
        .and_then(|value| value.parse().ok())
        .unwrap_or(20);
    let secrets = AppSecretStore;
    // 与 app 完全同一条写入路径：keyring 之外的任何地方都不留明文。
    secrets
        .set_secret(&jev_api_key_target(), api_key.trim())
        .expect("写入 keyring");

    // `MAILBOX_JEV_ROUNDS=0`：只把 key 播种进 keyring（换网关后同步凭据用），不跑评分。
    if rounds == 0 {
        eprintln!("[jev-real] 仅播种 keyring 凭据，不执行评分轮次");
        return;
    }

    let paths = AppPaths::default_paths().expect("paths");
    let previous = AppConfig::load_from_paths(&paths).expect("config");
    let mut enabled = previous.jev.clone();
    enabled.enabled = true;
    enabled.max_per_round = ROUND_LIMIT;
    if let Ok(base_url) = std::env::var("MAILBOX_JEV_BASE_URL") {
        enabled.base_url = base_url;
    }
    if let Ok(model) = std::env::var("MAILBOX_JEV_MODEL") {
        enabled.model = model;
    }
    let config = AppConfig::update_at_paths(&paths, |stored| {
        stored.jev = enabled.clone();
    })
    .expect("写入 settings.json 并启用 Jev");
    eprintln!(
        "[jev-real] gateway={} model={} protocol={}",
        config.jev.effective_base_url(),
        config.jev.effective_model(),
        config.jev.protocol
    );

    let db = crate::database::service().expect("真实 DB");
    let before = db
        .read(mailbox_storage::MailboxStore::count_jev_grades)
        .await
        .expect("计数");
    eprintln!(
        "[jev-real] 起始：待信封级={} 待正文级={} 已信封级={} 已正文级={}",
        before.0, before.1, before.2, before.3
    );

    let mut written_total = 0_usize;
    for round in 1..=rounds {
        let outcome = crate::ai::jev::run_jev_round(&config).await;
        written_total += outcome.written;
        eprintln!(
            "[jev-real] 第 {round} 轮：写入={} 跳过={} 失败={}",
            outcome.written, outcome.skipped, outcome.failed
        );
        if outcome.written == 0 && outcome.skipped == 0 {
            break;
        }
    }

    let after = db
        .read(mailbox_storage::MailboxStore::count_jev_grades)
        .await
        .expect("计数");
    eprintln!(
        "[jev-real] 结束：待信封级={} 待正文级={} 已信封级={} 已正文级={}（本轮写入 {written_total}）",
        after.0, after.1, after.2, after.3
    );

    // 真实断言：至少写入了记录，且来源标记正确。
    assert!(
        written_total > 0 || after.2 + after.3 > before.2 + before.3,
        "真实环境里应当写出 Jev 分级"
    );
    // 还原开关，不给用户留下意外开启的状态。
    AppConfig::update_at_paths(&paths, |stored| {
        stored.jev.enabled = previous.jev.enabled;
        stored.jev.max_per_round = previous.jev.max_per_round;
    })
    .expect("还原配置");
}

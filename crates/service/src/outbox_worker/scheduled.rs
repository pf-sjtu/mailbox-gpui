//! 定时发送独立扫描，避免被其他账户的 outbox 回放整轮阻塞。
use super::*;
use crate::runtime::worker_telemetry::{self, Round, Wake, Worker};

#[cfg(test)]
#[path = "scheduled/b5c_tests.rs"]
mod b5c_tests;

pub(super) fn acquire_scheduled_account(
    account: Uuid,
) -> Result<tokio::sync::OwnedSemaphorePermit, String> {
    crate::runtime::try_acquire_account(account)?.ok_or_else(|| "SCHEDULED_ACCOUNT_BUSY".to_owned())
}

pub(super) async fn scheduled_worker_loop() {
    let mut cause = Wake::Startup;
    let mut recover_on_next_round = true;
    loop {
        worker_telemetry::wake(Worker::ScheduledSend, cause);
        let mut outcome = Round::Failed;
        let recover_after_restart = recover_on_next_round;
        match crate::platform::spawn_blocking(move || {
            dispatch_scheduled_round_sync(recover_after_restart)
        })
        .await
        {
            Ok(Ok(ran)) => {
                recover_on_next_round &= !ran;
                outcome = Round::Completed;
            }
            Ok(Err(error)) => eprintln!("[scheduled-send] round failed: {error}"),
            Err(error) => eprintln!("[scheduled-send] worker failed: {error}"),
        }
        worker_telemetry::finish(Worker::ScheduledSend, outcome);
        let sleep_for = next_scheduled_sleep().await;
        cause = tokio::select! {
            () = SCHEDULED_WAKE.notified() => Wake::Signal,
            () = tokio::time::sleep(sleep_for) => Wake::Timer,
        };
    }
}

async fn next_scheduled_sleep() -> Duration {
    if crate::app_lock_blocks_background_work() {
        return OUTBOX_FALLBACK_INTERVAL;
    }
    let Ok(db) = crate::database::service() else {
        return OUTBOX_FALLBACK_INTERVAL;
    };
    let now = current_outbox_epoch_secs();
    let horizon =
        now.saturating_add(i64::try_from(OUTBOX_FALLBACK_INTERVAL.as_secs()).unwrap_or(600));
    let next_due = db
        .read(move |store| {
            Ok(store
                .list_due_scheduled_sends(horizon, 16)?
                .into_iter()
                .map(|send| send.scheduled_at_epoch_secs)
                .min())
        })
        .await
        .ok()
        .flatten();
    compute_next_sleep(next_due, now, OUTBOX_FALLBACK_INTERVAL)
}

fn dispatch_scheduled_round_sync(recover_after_restart: bool) -> Result<bool, String> {
    if crate::app_lock_blocks_background_work() {
        return Ok(false);
    }
    let paths = AppPaths::default_paths().map_err(|error| error.to_string())?;
    let store = MailboxStore::open_app_database(&paths).map_err(|error| error.to_string())?;
    let config = AppConfig::load_from_paths(&paths).map_err(|error| error.to_string())?;
    if recover_after_restart {
        // 主程序持有资料目录的实例锁。首轮开始前不存在仍在运行的本地派发者。
        store
            .fail_stale_scheduled_sends(0)
            .map_err(|error| error.to_string())?;
    }
    if let Err(error) = crate::message::repair_accepted_compose_attempts(&store, &paths, &config) {
        eprintln!("[compose-repair] {error}");
    }
    let sent = crate::message::dispatch_due_scheduled_sends(
        &store,
        &paths,
        &config,
        current_outbox_epoch_secs(),
        |account, draft, message_id| {
            smtp_send_for_account_blocking(account.id, draft.clone(), message_id)
        },
    )?;
    if sent > 0 {
        eprintln!("[scheduled-send] sent={sent}");
    }
    Ok(true)
}

#[cfg(test)]
pub(crate) async fn periodic_worker<F>(interval: Duration, round: F)
where
    F: Fn() -> Result<(), String> + Clone + Send + 'static,
{
    loop {
        let _ = crate::platform::spawn_blocking(round.clone()).await;
        tokio::time::sleep(interval).await;
    }
}

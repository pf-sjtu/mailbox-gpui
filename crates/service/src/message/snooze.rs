use std::time::Duration;

use crate::runtime::worker_telemetry::{self, Round, Wake, Worker};
use tokio::sync::Notify;

static SNOOZE_WAKE: Notify = Notify::const_new();
const BATCH_SIZE: u32 = 100;
const RESCAN_SECONDS: u64 = 60;

pub(crate) fn wake_snooze_worker() {
    SNOOZE_WAKE.notify_one();
}

pub(crate) fn spawn_snooze_worker() {
    crate::platform::spawn(async {
        let mut cause = Wake::Startup;
        loop {
            worker_telemetry::wake(Worker::Snooze, cause);
            let delay = match process_due().await {
                Ok(delay) => {
                    worker_telemetry::finish(Worker::Snooze, Round::Completed);
                    delay
                }
                Err(error) => {
                    eprintln!("延后提醒恢复失败：{error}");
                    worker_telemetry::finish(Worker::Snooze, Round::Failed);
                    Duration::from_secs(RESCAN_SECONDS)
                }
            };
            cause = tokio::select! {
                () = SNOOZE_WAKE.notified() => Wake::Signal,
                () = tokio::time::sleep(delay) => Wake::Timer,
            };
        }
    });
}

async fn process_due() -> mailbox_core::AppResult<Duration> {
    if crate::app_lock_blocks_background_work() {
        return Ok(Duration::from_secs(RESCAN_SECONDS));
    }
    let db = crate::database::service()?;
    let now = crate::runtime::now();
    let Some(due) = db
        .read(mailbox_storage::MailboxStore::next_snooze_due)
        .await?
    else {
        return Ok(Duration::from_secs(RESCAN_SECONDS));
    };
    if due > now {
        let remaining = u64::try_from(due.saturating_sub(now)).unwrap_or(RESCAN_SECONDS);
        return Ok(Duration::from_secs(remaining.min(RESCAN_SECONDS)));
    }
    let restored = db
        .write(move |store| store.unsnooze_due_messages_batch(crate::runtime::now(), BATCH_SIZE))
        .await?;
    if !restored.is_empty()
        && let Some(supervisor) = crate::runtime::SUPERVISOR.get()
    {
        let ids: Vec<String> = restored.iter().map(ToString::to_string).collect();
        supervisor
            .app
            .emit(crate::platform::AppEvent::MailSnoozeDue { message_ids: ids });
    }
    Ok(Duration::from_millis(100))
}

#[cfg(test)]
#[path = "snooze_tests.rs"]
mod snooze_tests;

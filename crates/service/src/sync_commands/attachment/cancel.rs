use super::{StreamError, attachment_unavailable};
use mailbox_core::AppError;
use std::{
    collections::HashMap,
    sync::{
        Arc, LazyLock, Mutex,
        atomic::{AtomicU8, Ordering},
    },
    time::{Duration, Instant},
};
use tokio::sync::Notify;
use uuid::Uuid;

const SAVE_RUNNING: u8 = 0;
const SAVE_CANCELLED: u8 = 1;
const SAVE_PUBLISHING: u8 = 2;
static SAVES: LazyLock<Mutex<SaveRegistry>> = LazyLock::new(|| Mutex::new(SaveRegistry::default()));

#[derive(Default)]
struct SaveRegistry {
    active: HashMap<Uuid, Arc<SaveControl>>,
    early_cancel: HashMap<Uuid, Instant>,
    finished: HashMap<Uuid, Instant>,
}

impl SaveRegistry {
    fn clear_stale(&mut self) {
        self.early_cancel
            .retain(|_, at| at.elapsed() < Duration::from_secs(30));
        self.finished
            .retain(|_, at| at.elapsed() < Duration::from_secs(30));
    }
}

#[derive(Default)]
pub(super) struct SaveControl {
    status: AtomicU8,
    pub(super) changed: Notify,
    #[cfg(test)]
    skip_app_lock_for_test: bool,
}

impl SaveControl {
    #[cfg(all(test, feature = "sqlcipher"))]
    pub(super) fn unlocked_for_test() -> Self {
        Self {
            skip_app_lock_for_test: true,
            ..Self::default()
        }
    }

    fn cancel(&self) -> bool {
        let cancelled = self
            .status
            .compare_exchange(
                SAVE_RUNNING,
                SAVE_CANCELLED,
                Ordering::AcqRel,
                Ordering::Acquire,
            )
            .is_ok();
        if cancelled {
            self.changed.notify_one();
        }
        cancelled
    }

    pub(super) fn check(&self) -> Result<(), StreamError> {
        if self.status.load(Ordering::Acquire) == SAVE_CANCELLED {
            return Err(StreamError::Cancelled);
        }
        #[cfg(test)]
        if self.skip_app_lock_for_test {
            return Ok(());
        }
        if crate::require_app_unlocked().is_err() {
            Err(StreamError::Locked)
        } else {
            Ok(())
        }
    }

    pub(super) fn begin_publish(&self) -> Result<(), StreamError> {
        self.check()?;
        self.claim_publish()
    }

    fn claim_publish(&self) -> Result<(), StreamError> {
        self.status
            .compare_exchange(
                SAVE_RUNNING,
                SAVE_PUBLISHING,
                Ordering::AcqRel,
                Ordering::Acquire,
            )
            .map(|_| ())
            .map_err(|_| StreamError::Cancelled)
    }
}

pub(super) struct SaveRegistration {
    id: Option<Uuid>,
    pub(super) control: Arc<SaveControl>,
}

impl SaveRegistration {
    pub(super) fn new(id: Option<&str>) -> Result<Self, AppError> {
        let id = id.map(Uuid::parse_str).transpose().map_err(|_| {
            AppError::validation("INVALID_ATTACHMENT_REQUEST_ID", "附件保存任务标识无效")
        })?;
        let control = Arc::new(SaveControl::default());
        if let Some(id) = id {
            let mut saves = SAVES
                .lock()
                .map_err(|_| attachment_unavailable("ATTACHMENT_UNAVAILABLE"))?;
            saves.clear_stale();
            if saves.active.contains_key(&id) {
                return Err(AppError::validation(
                    "ATTACHMENT_REQUEST_ACTIVE",
                    "附件保存任务已存在",
                ));
            }
            saves.finished.remove(&id);
            if saves.early_cancel.remove(&id).is_some() {
                control.cancel();
            }
            saves.active.insert(id, Arc::clone(&control));
        }
        Ok(Self { id, control })
    }
}

impl Drop for SaveRegistration {
    fn drop(&mut self) {
        self.control.cancel();
        if let Some(id) = self.id
            && let Ok(mut saves) = SAVES.lock()
        {
            saves.active.remove(&id);
            saves.clear_stale();
            if saves.finished.len() < 128 {
                saves.finished.insert(id, Instant::now());
            }
        }
    }
}

pub(super) fn cancel_request(request_id: &str) -> Result<bool, AppError> {
    let id = Uuid::parse_str(request_id).map_err(|_| {
        AppError::validation("INVALID_ATTACHMENT_REQUEST_ID", "附件保存任务标识无效")
    })?;
    let mut saves = SAVES
        .lock()
        .map_err(|_| attachment_unavailable("ATTACHMENT_UNAVAILABLE"))?;
    if let Some(control) = saves.active.get(&id) {
        return Ok(control.cancel());
    }
    // 保存和取消是独立 IPC。先到达的取消短时保留，避免快速单击无法中止。
    saves.clear_stale();
    if saves.finished.contains_key(&id) || saves.early_cancel.len() >= 128 {
        return Ok(false);
    }
    saves.early_cancel.insert(id, Instant::now());
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cancellation_before_registration_or_publish_prevents_publish() {
        let id = Uuid::new_v4().to_string();
        assert!(cancel_request(&id).unwrap());
        let pending = SaveRegistration::new(Some(&id)).unwrap();
        assert!(matches!(
            pending.control.claim_publish(),
            Err(StreamError::Cancelled)
        ));
        drop(pending);
        assert!(!cancel_request(&id).unwrap());
    }

    #[test]
    fn completed_publish_claim_cannot_be_reported_as_cancelled() {
        let id = Uuid::new_v4().to_string();
        let pending = SaveRegistration::new(Some(&id)).unwrap();
        pending.control.claim_publish().unwrap();
        assert!(!cancel_request(&id).unwrap());
    }
}

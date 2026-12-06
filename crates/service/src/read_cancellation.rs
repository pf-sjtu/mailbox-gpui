use mailbox_storage::MailboxStore;
use std::{
    collections::{HashMap, VecDeque},
    future::Future,
    sync::{
        Arc, LazyLock, Mutex,
        atomic::{AtomicBool, Ordering},
    },
};
use tokio::sync::Notify;
use uuid::Uuid;

const CANCELLED: &str = "STATS_REQUEST_CANCELLED";
const STATE_UNAVAILABLE: &str = "STATS_REQUEST_STATE_UNAVAILABLE";
const MAX_EARLY_CANCELLATIONS: usize = 128;

#[derive(Debug, Clone, Default)]
pub(crate) struct ReadCancellation(Arc<CancellationState>);

#[derive(Debug, Default)]
struct CancellationState {
    cancelled: AtomicBool,
    changed: Notify,
}

impl ReadCancellation {
    pub(crate) fn cancel(&self) {
        if !self.0.cancelled.swap(true, Ordering::AcqRel) {
            self.0.changed.notify_waiters();
        }
    }

    fn is_cancelled(&self) -> bool {
        self.0.cancelled.load(Ordering::Acquire)
    }

    pub(crate) fn check(&self) -> Result<(), String> {
        if self.is_cancelled() {
            Err(CANCELLED.to_owned())
        } else {
            Ok(())
        }
    }

    pub(crate) async fn wait<F: Future>(&self, future: F) -> Result<F::Output, String> {
        let cancelled = self.0.changed.notified();
        self.check()?;
        tokio::select! {
            biased;
            () = cancelled => Err(CANCELLED.to_owned()),
            result = future => {
                self.check()?;
                Ok(result)
            }
        }
    }

    pub(crate) fn with_sql<R>(
        &self,
        store: &MailboxStore,
        operation: impl FnOnce(&MailboxStore) -> Result<R, String>,
    ) -> Result<R, String> {
        self.check()?;
        let cancellation = self.clone();
        let result = store
            .with_read_cancellation(move || cancellation.is_cancelled(), operation)
            .map_err(|error| error.to_string())?;
        self.check()?;
        result
    }
}

#[derive(Default)]
struct Requests {
    active: HashMap<Uuid, ReadCancellation>,
    early_cancellations: VecDeque<Uuid>,
}

impl Requests {
    fn register(&mut self, id: Uuid) -> Result<ReadCancellation, String> {
        if self.early_cancellations.contains(&id) {
            return Err(CANCELLED.to_owned());
        }
        let std::collections::hash_map::Entry::Vacant(entry) = self.active.entry(id) else {
            return Err("STATS_REQUEST_ALREADY_RUNNING".to_owned());
        };
        Ok(entry.insert(ReadCancellation::default()).clone())
    }

    fn cancel(&mut self, id: Uuid) {
        if let Some(cancellation) = self.active.get(&id) {
            cancellation.cancel();
        } else if !self.early_cancellations.contains(&id) {
            self.early_cancellations.push_back(id);
            if self.early_cancellations.len() > MAX_EARLY_CANCELLATIONS {
                self.early_cancellations.pop_front();
            }
        }
    }
}

static REQUESTS: LazyLock<Mutex<Requests>> = LazyLock::new(Mutex::default);

pub(crate) struct ReadRequest {
    id: Uuid,
    pub(crate) cancellation: ReadCancellation,
}

impl ReadRequest {
    pub(crate) fn begin(request_id: Option<Uuid>) -> Result<Self, String> {
        let id = request_id.unwrap_or_else(Uuid::new_v4);
        let cancellation = REQUESTS
            .lock()
            .map_err(|_| STATE_UNAVAILABLE)?
            .register(id)?;
        Ok(Self { id, cancellation })
    }
}

impl Drop for ReadRequest {
    fn drop(&mut self) {
        self.cancellation.cancel();
        if let Ok(mut requests) = REQUESTS.lock() {
            requests.active.remove(&self.id);
        }
    }
}

pub(crate) fn cancel_request(id: Uuid) -> Result<(), String> {
    REQUESTS.lock().map_err(|_| STATE_UNAVAILABLE)?.cancel(id);
    Ok(())
}

pub(crate) fn cancel_all_requests() {
    if let Ok(requests) = REQUESTS.lock() {
        for cancellation in requests.active.values() {
            cancellation.cancel();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{CANCELLED, ReadCancellation, Requests};
    use std::{future::pending, time::Duration};
    use uuid::Uuid;

    #[test]
    fn early_and_late_cancellation_do_not_affect_the_replacement_request() {
        let mut requests = Requests::default();
        let early = Uuid::new_v4();
        requests.cancel(early);
        assert_eq!(requests.register(early).unwrap_err(), CANCELLED);

        let old = Uuid::new_v4();
        let old_cancellation = requests.register(old).unwrap();
        assert!(requests.register(old).is_err());
        requests.cancel(old);
        assert_eq!(old_cancellation.check().unwrap_err(), CANCELLED);
        requests.active.remove(&old);

        let replacement = requests.register(Uuid::new_v4()).unwrap();
        requests.cancel(old);
        assert!(replacement.check().is_ok());
    }

    #[tokio::test]
    async fn cancelling_releases_a_waiter_before_its_resource_is_ready() {
        let cancellation = ReadCancellation::default();
        let waiting = cancellation.wait(pending::<()>());
        let cancel = async {
            tokio::task::yield_now().await;
            cancellation.cancel();
        };
        let (result, ()) = tokio::time::timeout(Duration::from_secs(1), async {
            tokio::join!(waiting, cancel)
        })
        .await
        .unwrap();
        assert_eq!(result.unwrap_err(), CANCELLED);
    }
}

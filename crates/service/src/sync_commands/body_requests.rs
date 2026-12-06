use std::collections::{HashMap, VecDeque, hash_map::Entry};
use std::sync::{LazyLock, Mutex};
use tokio::sync::{OwnedSemaphorePermit, oneshot};
use uuid::Uuid;

const CANCELED: &str = "MESSAGE_BODY_REQUEST_CANCELED";
const MAX_RECENT_CANCELLATIONS: usize = 128;

#[derive(Default)]
struct BodyRequests {
    active: HashMap<Uuid, oneshot::Sender<()>>,
    canceled: VecDeque<Uuid>,
}

static BODY_REQUESTS: LazyLock<Mutex<BodyRequests>> = LazyLock::new(Mutex::default);

pub(super) fn cancel(id: Uuid) -> Result<(), String> {
    let mut requests = BODY_REQUESTS.lock().map_err(|error| error.to_string())?;
    requests.active.remove(&id);
    // IPC 可能先送达取消，再送达原请求。保留最近取消的 ID 用来挡住这类迟到请求。
    requests.canceled.push_back(id);
    if requests.canceled.len() > MAX_RECENT_CANCELLATIONS {
        requests.canceled.pop_front();
    }
    Ok(())
}

pub(super) struct BodyRequest {
    id: Uuid,
    cancellation: oneshot::Receiver<()>,
}

impl BodyRequest {
    pub(super) fn register(id: Uuid) -> Result<Self, String> {
        let mut requests = BODY_REQUESTS.lock().map_err(|error| error.to_string())?;
        if requests.canceled.contains(&id) {
            return Err(CANCELED.to_owned());
        }
        let Entry::Vacant(entry) = requests.active.entry(id) else {
            return Err("MESSAGE_BODY_REQUEST_DUPLICATE".to_owned());
        };
        let (sender, cancellation) = oneshot::channel();
        entry.insert(sender);
        Ok(Self { id, cancellation })
    }

    pub(super) fn check(&mut self) -> Result<(), String> {
        match self.cancellation.try_recv() {
            Err(oneshot::error::TryRecvError::Empty) => Ok(()),
            _ => Err(CANCELED.to_owned()),
        }
    }

    pub(super) async fn run_until_cancelled<T>(
        &mut self,
        operation: impl std::future::Future<Output = Result<T, String>>,
    ) -> Result<T, String> {
        tokio::select! {
            biased;
            _ = &mut self.cancellation => Err(CANCELED.to_owned()),
            result = operation => result,
        }
    }
}

impl Drop for BodyRequest {
    fn drop(&mut self) {
        if let Ok(mut requests) = BODY_REQUESTS.lock() {
            requests.active.remove(&self.id);
        }
    }
}

pub(super) async fn foreground_for_body(
    account: Uuid,
    request: Option<&mut BodyRequest>,
) -> Result<(OwnedSemaphorePermit, OwnedSemaphorePermit), String> {
    let Some(request) = request else {
        return crate::runtime::acquire_foreground(account).await;
    };
    let permits = tokio::select! {
        biased;
        _ = &mut request.cancellation => return Err(CANCELED.to_owned()),
        result = crate::runtime::acquire_foreground(account) => result?,
    };
    request.check()?;
    Ok(permits)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn canceled_reader_releases_waiting_lane() {
        let account = Uuid::new_v4();
        let busy_lane = crate::runtime::acquire_account_foreground(account)
            .await
            .unwrap();
        let id = Uuid::new_v4();
        let mut request = BodyRequest::register(id).unwrap();
        let mut queued = std::pin::pin!(foreground_for_body(account, Some(&mut request)));
        assert!(
            tokio::time::timeout(std::time::Duration::ZERO, &mut queued)
                .await
                .is_err()
        );
        cancel(id).unwrap();
        assert!(matches!(queued.await, Err(error) if error == CANCELED));
        drop(busy_lane);
        assert!(
            crate::runtime::acquire_account_foreground(account)
                .await
                .is_ok()
        );
    }

    #[test]
    fn cancel_before_start_blocks_a_late_ipc_request() {
        let id = Uuid::new_v4();
        cancel(id).unwrap();
        assert!(matches!(BodyRequest::register(id), Err(error) if error == CANCELED));
    }
}

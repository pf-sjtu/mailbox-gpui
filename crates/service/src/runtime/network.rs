use super::*;

#[cfg(windows)]
#[path = "network_windows.rs"]
mod windows;
#[cfg(windows)]
pub(crate) use windows::{start_native_recovery_monitor, stop_native_recovery_monitor};

/// 瞬时失败退避的上界（Inbox 指数退避封顶 5min、普通文件夹 10min）；
/// 认证失败的 60min 长退避超出此窗口，网络恢复时保持不动，避免反复错误登录。
const TRANSIENT_BACKOFF_HORIZON: Duration = Duration::from_mins(11);
const NETWORK_RESTORE_DEBOUNCE: Duration = Duration::from_secs(3);
static LAST_NETWORK_RESTORE: Mutex<Option<Instant>> = Mutex::new(None);

/// 网络恢复信号（Windows 原生通知与前端 `online` 事件共用）：断网期间 IDLE 连接多为半开，
/// 因此停掉重建并清冷却；同时把瞬时失败的到期时间拉到现在，并实施 3s 防抖。
///
/// # Errors
///
/// 同步请求无效、调度器不可用或任务执行失败时返回结构化业务错误。
pub fn runtime_network_restored() -> Result<usize, AppError> {
    crate::require_app_unlocked().map_err(|_| AppError::validation("APP_LOCKED", "应用已锁定"))?;
    Ok(network_restored_debounced(
        &LAST_NETWORK_RESTORE,
        Instant::now(),
    ))
}

pub(crate) fn network_restored_debounced(gate: &Mutex<Option<Instant>>, now: Instant) -> usize {
    if let Ok(mut last) = gate.lock() {
        if last.is_some_and(|prev| now.duration_since(prev) < NETWORK_RESTORE_DEBOUNCE) {
            return 0;
        }
        *last = Some(now);
    }
    let moved = network_restored(now);
    wake_periodic_loop();
    moved
}

pub(crate) fn network_restored(now: Instant) -> usize {
    idle::clear_cooldowns();
    // 退出的 IDLE 任务会把各自 Inbox 标为立即到期；下一次收信成功后由 maybe_start 重建。
    idle::stop_all();
    let Ok(failures) = FAILURES.get_or_init(|| Mutex::new(HashMap::new())).lock() else {
        return 0;
    };
    let Ok(mut due) = NEXT_DUE.get_or_init(|| Mutex::new(HashMap::new())).lock() else {
        return 0;
    };
    pull_forward_transient_dues(&failures, &mut due, now)
}

/// 仅调整仍处于瞬时退避窗口内的失败目标；返回被提前的目标数。
pub(crate) fn pull_forward_transient_dues(
    failures: &HashMap<ScheduleKey, u32>,
    due: &mut HashMap<ScheduleKey, Instant>,
    now: Instant,
) -> usize {
    let horizon = now + TRANSIENT_BACKOFF_HORIZON;
    let mut moved = 0;
    for key in failures.keys() {
        if let Some(at) = due.get_mut(key)
            && *at > now
            && *at <= horizon
        {
            *at = now;
            moved += 1;
        }
    }
    moved
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pulls_forward_only_transient_failures_and_keeps_auth_backoff() {
        let now = Instant::now();
        let account = Uuid::new_v4();
        let inbox = (account, Some(Uuid::new_v4()));
        let folder = (account, Some(Uuid::new_v4()));
        let auth = (Uuid::new_v4(), None);
        let healthy = (account, Some(Uuid::new_v4()));
        let failures = HashMap::from([(inbox, 3), (folder, 1), (auth, 1)]);
        let mut due = HashMap::from([
            (inbox, now + Duration::from_mins(4)),
            (folder, now + Duration::from_mins(10)),
            (auth, now + Duration::from_hours(1)),
            (healthy, now + Duration::from_mins(5)),
        ]);

        let moved = pull_forward_transient_dues(&failures, &mut due, now);

        assert_eq!(moved, 2);
        assert_eq!(due[&inbox], now);
        assert_eq!(due[&folder], now);
        assert_eq!(
            due[&auth],
            now + Duration::from_hours(1),
            "auth backoff untouched"
        );
        assert_eq!(
            due[&healthy],
            now + Duration::from_mins(5),
            "successful targets keep cadence"
        );
    }

    #[test]
    fn already_due_targets_are_not_counted() {
        let now = Instant::now();
        let key = (Uuid::new_v4(), None);
        let failures = HashMap::from([(key, 2)]);
        let mut due = HashMap::from([(key, now)]);
        assert_eq!(pull_forward_transient_dues(&failures, &mut due, now), 0);
    }

    #[test]
    fn network_restore_debounces_within_three_seconds() {
        let gate = Mutex::new(None);
        let t0 = Instant::now();
        let key = (Uuid::new_v4(), None);
        FAILURES
            .get_or_init(|| Mutex::new(HashMap::new()))
            .lock()
            .expect("failures")
            .insert(key, 1);
        NEXT_DUE
            .get_or_init(|| Mutex::new(HashMap::new()))
            .lock()
            .expect("due")
            .insert(key, t0 + Duration::from_mins(3));
        assert_eq!(network_restored_debounced(&gate, t0), 1);

        // 3s 内再次触发被防抖忽略，不会再次拉前到期时间
        NEXT_DUE
            .get_or_init(|| Mutex::new(HashMap::new()))
            .lock()
            .expect("due")
            .insert(key, t0 + Duration::from_mins(3));
        assert_eq!(
            network_restored_debounced(&gate, t0 + Duration::from_secs(2)),
            0
        );
        assert_eq!(
            network_restored_debounced(&gate, t0 + Duration::from_secs(4)),
            1
        );
    }
}

use super::*;

/// 当前配置的用户轮询间隔（秒），默认 60s、下限 60s。
pub(crate) fn poll_interval_secs() -> u64 {
    AppConfig::load_default()
        .ok()
        .and_then(|c| c.sync)
        .map_or(60, |p| u64::from(p.poll_interval_minutes).max(1) * 60)
}

/// 单任务预算：按本次要处理的文件夹数缩放。
///
/// 固定部分覆盖登录/凭据刷新/目录发现，之后每夹给一份 `FOLDER_SYNC_TIMEOUT`；
/// 上限 `SYNC_BUDGET_MAX` 防止坏账号长期占槽。
pub(crate) fn sync_budget_for(folders: usize) -> Duration {
    let folders = u32::try_from(folders.max(1)).unwrap_or(u32::MAX);
    crate::sync_commands::FOLDER_SYNC_TIMEOUT
        .saturating_mul(folders)
        .saturating_add(SYNC_BUDGET_BASE)
        .min(SYNC_BUDGET_MAX)
}

/// 批任务终态：逐夹按成败回写 due。
///
/// - 成功夹：`inbox` → 用户轮询间隔，`folder` → `max(10min, 轮询)`；
/// - 失败夹：认证类错误 60min 长退避，其余指数退避；
/// - 整任务失败：所有请求夹统一退避（认证失败同样 60min）；
/// - 请求了但未出报告的夹（中途取消/锁定）：温和退避防立即重跑。
pub(crate) fn write_batch_due(
    failures: &mut HashMap<ScheduleKey, u32>,
    due: &mut HashMap<ScheduleKey, Instant>,
    account: Uuid,
    folder_ids: &[Uuid],
    result: &Result<AccountSyncReportDto, String>,
    inbox_ids: &[String],
) {
    let now = Instant::now();
    match result {
        Ok(report) => {
            let reported: std::collections::HashSet<Uuid> = report
                .folders
                .iter()
                .filter_map(|f| f.folder_id.parse().ok())
                .collect();
            for folder in &report.folders {
                let Ok(folder_id) = folder.folder_id.parse::<Uuid>() else {
                    continue;
                };
                let key = (account, Some(folder_id));
                let scope = if inbox_ids.contains(&folder.folder_id) {
                    "inbox"
                } else {
                    "folder"
                };
                if let Some(error) = &folder.error {
                    let attempt = failures.entry(key).or_default();
                    *attempt = attempt.saturating_add(1);
                    due.insert(
                        key,
                        now + failure_backoff(authentication_rejected(error), scope, *attempt),
                    );
                } else {
                    failures.remove(&key);
                    let seconds = success_due_secs(scope, poll_interval_secs());
                    due.insert(key, now + Duration::from_secs(seconds));
                }
            }
            for folder_id in folder_ids.iter().filter(|id| !reported.contains(*id)) {
                // 预算/超时截断导致「未上报」：不算失败，短间隔续跑。
                let key = (account, Some(*folder_id));
                failures.remove(&key);
                due.insert(key, now + DEFERRED_FOLDER_DELAY);
            }
        }
        Err(error) => {
            // 整个任务被预算截断：先短间隔续一次；连续撞预算才算真失败进入退避，
            // 否则卡死会话会每 15s 反复撞服务端。
            if error == "SYNC_DEADLINE_EXCEEDED" {
                for folder_id in folder_ids {
                    let key = (account, Some(*folder_id));
                    let attempt = failures.entry(key).or_default();
                    *attempt = attempt.saturating_add(1);
                    // Inbox 不能跟着普通夹吃 10min 退避。
                    let scope = if inbox_ids.contains(&folder_id.to_string()) {
                        "inbox"
                    } else {
                        "folder"
                    };
                    let delay = if *attempt == 1 {
                        DEFERRED_FOLDER_DELAY
                    } else {
                        failure_backoff(false, scope, *attempt)
                    };
                    due.insert(key, now + delay);
                }
                return;
            }
            let auth = authentication_rejected(error);
            for folder_id in folder_ids {
                let key = (account, Some(*folder_id));
                let attempt = failures.entry(key).or_default();
                *attempt = attempt.saturating_add(1);
                due.insert(key, now + failure_backoff(auth, "folder", *attempt));
            }
        }
    }
}

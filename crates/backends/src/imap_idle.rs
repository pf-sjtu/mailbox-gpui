//! IMAP IDLE 长连接调度 `PoC`。

use mailbox_core::FolderId;
use serde::{Deserialize, Serialize};
use std::time::{Duration, Instant};

/// 单账户 IMAP IDLE 调度策略。
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub struct ImapIdlePolicy {
    /// 单账户最多保持的 IDLE 连接数。
    pub max_idle_connections: usize,
    /// 连接进入 IDLE 后多久主动续约。
    pub renew_after: Duration,
    /// fake-idle 兜底轮询周期。
    pub fake_idle_interval: Duration,
    /// 初始重连退避。
    pub reconnect_initial_delay: Duration,
    /// 最大重连退避。
    pub reconnect_max_delay: Duration,
}

impl Default for ImapIdlePolicy {
    fn default() -> Self {
        Self {
            max_idle_connections: 2,
            renew_after: Duration::from_mins(10),
            fake_idle_interval: Duration::from_mins(2),
            reconnect_initial_delay: Duration::from_secs(1),
            reconnect_max_delay: Duration::from_mins(5),
        }
    }
}

/// 账户内某文件夹的 IDLE 优先级输入。
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub struct IdleFolderCandidate {
    /// 文件夹 ID。
    pub folder_id: FolderId,
    /// 是否是用户当前查看或最近活跃的文件夹。
    pub active: bool,
    /// 是否是收件箱或其他特殊文件夹。
    pub special: bool,
    /// 是否被用户订阅。
    pub subscribed: bool,
}

/// 分配给一个 IDLE 连接的文件夹。
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub struct IdleAssignment {
    /// 文件夹 ID。
    pub folder_id: FolderId,
    /// 分数越高越优先。
    pub score: u8,
}

/// 未分配 IDLE 连接时的 fake-idle 轮询任务。
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub struct FakeIdlePoll {
    /// 需要轮询同步的文件夹 ID。
    pub folder_id: FolderId,
    /// 下次轮询间隔。
    pub interval: Duration,
}

/// 单文件夹 IDLE 连接的恢复状态。
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub struct IdleReconnectState {
    /// 连续失败次数。
    pub consecutive_failures: u32,
}

impl IdleReconnectState {
    /// 新建无失败状态。
    #[must_use]
    pub const fn new() -> Self {
        Self {
            consecutive_failures: 0,
        }
    }

    /// 记录一次失败并推进失败计数。
    pub fn record_failure(&mut self) {
        self.consecutive_failures = self.consecutive_failures.saturating_add(1);
    }

    /// 记录一次成功并重置退避。
    pub fn record_success(&mut self) {
        self.consecutive_failures = 0;
    }
}

impl Default for IdleReconnectState {
    fn default() -> Self {
        Self::new()
    }
}

/// IDLE 断线后的恢复计划。
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub struct IdleRecoveryPlan {
    /// 多久后尝试重连。
    pub reconnect_after: Duration,
    /// 退避期间 fake-idle 轮询间隔。
    pub fake_idle_interval: Duration,
}

/// IDLE 推送事件对应的同步触发。
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub struct IdleSyncTrigger {
    /// 触发同步的文件夹。
    pub folder_id: FolderId,
    /// 触发原因。
    pub reason: IdleSyncReason,
}

/// IDLE 同步触发原因。
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum IdleSyncReason {
    /// 服务端 IDLE 推送了新数据。
    ServerPush,
    /// 主动续约前做一次对账同步。
    Renew,
    /// fake-idle 轮询兜底。
    FakeIdle,
}

impl ImapIdlePolicy {
    /// 计算应保持 IDLE 的文件夹集合。
    ///
    /// IMAP IDLE 通常一条连接只能监听一个 selected mailbox，因此这里按
    /// active > special > subscribed 的顺序分配有限连接。未分配的文件夹走轮询。
    #[must_use]
    pub fn plan_assignments(&self, candidates: &[IdleFolderCandidate]) -> Vec<IdleAssignment> {
        if self.max_idle_connections == 0 {
            return Vec::new();
        }
        let mut assignments = candidates
            .iter()
            .copied()
            .filter(|candidate| candidate.active || candidate.special || candidate.subscribed)
            .map(|candidate| IdleAssignment {
                folder_id: candidate.folder_id,
                score: priority_score(candidate),
            })
            .collect::<Vec<_>>();
        assignments.sort_by(|left, right| {
            right
                .score
                .cmp(&left.score)
                .then_with(|| left.folder_id.cmp(&right.folder_id))
        });
        assignments.truncate(self.max_idle_connections);
        assignments
    }

    /// 计算当前 IDLE 会话的主动续约时间。
    #[must_use]
    pub fn renewal_deadline(&self, entered_idle_at: Instant) -> Instant {
        entered_idle_at + self.renew_after
    }

    /// 判断当前 IDLE 会话是否需要主动续约。
    #[must_use]
    pub fn should_renew(&self, entered_idle_at: Instant, now: Instant) -> bool {
        now >= self.renewal_deadline(entered_idle_at)
    }

    /// 计算未分配 IDLE 连接的 fake-idle 轮询任务。
    #[must_use]
    pub fn plan_fake_idle_polls(&self, candidates: &[IdleFolderCandidate]) -> Vec<FakeIdlePoll> {
        let idle_folders = self
            .plan_assignments(candidates)
            .into_iter()
            .map(|assignment| assignment.folder_id)
            .collect::<std::collections::HashSet<_>>();
        candidates
            .iter()
            .copied()
            .filter(|candidate| {
                (candidate.active || candidate.special || candidate.subscribed)
                    && !idle_folders.contains(&candidate.folder_id)
            })
            .map(|candidate| FakeIdlePoll {
                folder_id: candidate.folder_id,
                interval: self.fake_idle_interval,
            })
            .collect()
    }

    /// 服务端 IDLE 推送到达时生成同步触发。
    #[must_use]
    pub const fn server_push_trigger(&self, folder_id: FolderId) -> IdleSyncTrigger {
        IdleSyncTrigger {
            folder_id,
            reason: IdleSyncReason::ServerPush,
        }
    }

    /// 主动续约前生成同步触发。
    #[must_use]
    pub const fn renew_trigger(&self, folder_id: FolderId) -> IdleSyncTrigger {
        IdleSyncTrigger {
            folder_id,
            reason: IdleSyncReason::Renew,
        }
    }

    /// fake-idle 轮询时生成同步触发。
    #[must_use]
    pub const fn fake_idle_trigger(&self, folder_id: FolderId) -> IdleSyncTrigger {
        IdleSyncTrigger {
            folder_id,
            reason: IdleSyncReason::FakeIdle,
        }
    }

    /// 根据连续失败次数计算断线重连计划。
    ///
    /// `jitter_ratio` 会被限制在 `[-0.2, 0.2]`，由调用方注入随机值，便于测试保持确定性。
    #[must_use]
    pub fn recovery_plan(&self, state: IdleReconnectState, jitter_ratio: f64) -> IdleRecoveryPlan {
        let exponent = state.consecutive_failures.saturating_sub(1).min(31);
        let multiplier = 1_u32.checked_shl(exponent).unwrap_or(u32::MAX);
        let base = self.reconnect_initial_delay.saturating_mul(multiplier);
        let capped = base.min(self.reconnect_max_delay);
        IdleRecoveryPlan {
            reconnect_after: apply_jitter(capped, jitter_ratio.clamp(-0.2, 0.2)),
            fake_idle_interval: self.fake_idle_interval,
        }
    }
}

fn priority_score(candidate: IdleFolderCandidate) -> u8 {
    u8::from(candidate.subscribed)
        + u8::from(candidate.special) * 4
        + u8::from(candidate.active) * 8
}

fn apply_jitter(duration: Duration, ratio: f64) -> Duration {
    Duration::from_secs_f64((duration.as_secs_f64() * (1.0 + ratio)).max(0.0))
}

#[cfg(test)]
mod tests {
    use super::*;
    use uuid::Uuid;

    #[test]
    fn active_and_special_folders_win_limited_idle_slots() {
        let active = Uuid::new_v4();
        let inbox = Uuid::new_v4();
        let archive = Uuid::new_v4();
        let policy = ImapIdlePolicy {
            max_idle_connections: 2,
            renew_after: Duration::from_mins(10),
            fake_idle_interval: Duration::from_mins(2),
            reconnect_initial_delay: Duration::from_secs(1),
            reconnect_max_delay: Duration::from_mins(5),
        };

        let assignments = policy.plan_assignments(&[
            IdleFolderCandidate {
                folder_id: archive,
                active: false,
                special: false,
                subscribed: true,
            },
            IdleFolderCandidate {
                folder_id: inbox,
                active: false,
                special: true,
                subscribed: true,
            },
            IdleFolderCandidate {
                folder_id: active,
                active: true,
                special: false,
                subscribed: false,
            },
        ]);

        assert_eq!(
            assignments
                .into_iter()
                .map(|assignment| assignment.folder_id)
                .collect::<Vec<_>>(),
            vec![active, inbox]
        );
    }

    #[test]
    fn zero_idle_connections_falls_back_to_polling() {
        let policy = ImapIdlePolicy {
            max_idle_connections: 0,
            renew_after: Duration::from_mins(10),
            fake_idle_interval: Duration::from_mins(2),
            reconnect_initial_delay: Duration::from_secs(1),
            reconnect_max_delay: Duration::from_mins(5),
        };

        assert!(policy.plan_assignments(&[]).is_empty());
    }

    #[test]
    fn unassigned_candidates_get_fake_idle_polling() {
        let inbox = Uuid::new_v4();
        let archive = Uuid::new_v4();
        let policy = ImapIdlePolicy {
            max_idle_connections: 1,
            renew_after: Duration::from_mins(10),
            fake_idle_interval: Duration::from_secs(90),
            reconnect_initial_delay: Duration::from_secs(1),
            reconnect_max_delay: Duration::from_mins(5),
        };

        let polls = policy.plan_fake_idle_polls(&[
            IdleFolderCandidate {
                folder_id: inbox,
                active: false,
                special: true,
                subscribed: true,
            },
            IdleFolderCandidate {
                folder_id: archive,
                active: false,
                special: false,
                subscribed: true,
            },
        ]);

        assert_eq!(
            polls,
            vec![FakeIdlePoll {
                folder_id: archive,
                interval: Duration::from_secs(90)
            }]
        );
    }

    #[test]
    fn renewal_due_after_policy_deadline() {
        let policy = ImapIdlePolicy::default();
        let entered = Instant::now();

        assert!(!policy.should_renew(entered, entered + Duration::from_secs(599)));
        assert!(policy.should_renew(entered, entered + Duration::from_mins(10)));
    }

    #[test]
    fn reconnect_backoff_doubles_caps_and_applies_jitter() {
        let policy = ImapIdlePolicy::default();
        let mut state = IdleReconnectState::new();
        state.record_failure();
        assert_eq!(
            policy.recovery_plan(state, 0.0).reconnect_after,
            Duration::from_secs(1)
        );

        state.record_failure();
        assert_eq!(
            policy.recovery_plan(state, 0.2).reconnect_after,
            Duration::from_millis(2400)
        );

        state.consecutive_failures = 20;
        assert_eq!(
            policy.recovery_plan(state, 0.0).reconnect_after,
            Duration::from_mins(5)
        );
        state.record_success();
        assert_eq!(state.consecutive_failures, 0);
    }

    #[test]
    fn idle_events_turn_into_sync_triggers() {
        let folder_id = Uuid::new_v4();
        let policy = ImapIdlePolicy::default();

        assert_eq!(
            policy.server_push_trigger(folder_id),
            IdleSyncTrigger {
                folder_id,
                reason: IdleSyncReason::ServerPush
            }
        );
        assert_eq!(
            policy.fake_idle_trigger(folder_id).reason,
            IdleSyncReason::FakeIdle
        );
    }
}

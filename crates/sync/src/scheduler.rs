//! 多账户同步调度与连接池预算。

use mailbox_core::{AccountId, FolderId};
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, HashSet},
    time::{Duration, Instant},
};

/// 同步调度策略。
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub struct SyncSchedulerPolicy {
    /// 全局最大并发同步任务数。
    pub max_global_concurrent: usize,
    /// 单账户最大并发同步任务数。
    pub max_per_account_concurrent: usize,
}

impl Default for SyncSchedulerPolicy {
    fn default() -> Self {
        Self {
            max_global_concurrent: 8,
            max_per_account_concurrent: 3,
        }
    }
}

/// 候选同步文件夹。
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub struct SyncFolderCandidate {
    /// 账户 ID。
    pub account_id: AccountId,
    /// 文件夹 ID。
    pub folder_id: FolderId,
    /// 文件夹同步优先级。
    pub priority: SyncFolderPriority,
    /// 是否已收到 IDLE/fake-idle 或手动刷新触发。
    pub pending: bool,
}

/// 文件夹同步优先级。
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum SyncFolderPriority {
    /// 未进入常规同步范围。
    Other,
    /// 已订阅并进入后台同步范围。
    Subscribed,
    /// 收件箱或特殊文件夹。
    Special,
    /// 用户当前查看或最近活跃文件夹。
    Active,
}

/// 正在执行的同步任务。
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Hash)]
pub struct SyncInFlight {
    /// 账户 ID。
    pub account_id: AccountId,
    /// 文件夹 ID。
    pub folder_id: FolderId,
}

/// 本轮调度出的同步任务。
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub struct SyncTaskAssignment {
    /// 账户 ID。
    pub account_id: AccountId,
    /// 文件夹 ID。
    pub folder_id: FolderId,
    /// 分数越高越优先。
    pub score: u8,
}

impl SyncSchedulerPolicy {
    /// 根据候选任务与当前 in-flight 状态计算下一批同步任务。
    ///
    /// 同一文件夹已经在同步中时不会重复调度；全局与单账户并发预算同时生效。
    #[must_use]
    pub fn plan_batch(
        &self,
        candidates: &[SyncFolderCandidate],
        in_flight: &[SyncInFlight],
    ) -> Vec<SyncTaskAssignment> {
        if self.max_global_concurrent == 0 || self.max_per_account_concurrent == 0 {
            return Vec::new();
        }
        let occupied = in_flight.iter().copied().collect::<HashSet<_>>();
        let mut per_account_running = running_counts(in_flight);
        let global_remaining = self.max_global_concurrent.saturating_sub(in_flight.len());
        if global_remaining == 0 {
            return Vec::new();
        }

        let mut ranked = candidates
            .iter()
            .copied()
            .filter(|candidate| {
                candidate.pending || candidate.priority != SyncFolderPriority::Other
            })
            .filter(|candidate| {
                !occupied.contains(&SyncInFlight {
                    account_id: candidate.account_id,
                    folder_id: candidate.folder_id,
                })
            })
            .map(|candidate| SyncTaskAssignment {
                account_id: candidate.account_id,
                folder_id: candidate.folder_id,
                score: sync_priority_score(candidate),
            })
            .collect::<Vec<_>>();
        ranked.sort_by(|left, right| {
            right
                .score
                .cmp(&left.score)
                .then_with(|| left.account_id.cmp(&right.account_id))
                .then_with(|| left.folder_id.cmp(&right.folder_id))
        });

        let mut assignments = Vec::new();
        for candidate in ranked {
            if assignments.len() >= global_remaining {
                break;
            }
            let running = per_account_running.entry(candidate.account_id).or_insert(0);
            if *running >= self.max_per_account_concurrent {
                continue;
            }
            *running += 1;
            assignments.push(candidate);
        }
        assignments
    }
}

/// 连接池回收策略。
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub struct ConnectionPoolPolicy {
    /// 单账户最多保留的空闲连接数。
    pub max_idle_per_account: usize,
    /// 空闲多久后回收连接。
    pub idle_timeout: Duration,
}

impl Default for ConnectionPoolPolicy {
    fn default() -> Self {
        Self {
            max_idle_per_account: 3,
            idle_timeout: Duration::from_mins(5),
        }
    }
}

/// 空闲连接元数据。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IdleConnection {
    /// 账户 ID。
    pub account_id: AccountId,
    /// 上次使用时间。
    pub last_used_at: Instant,
}

impl ConnectionPoolPolicy {
    /// 判断某条空闲连接是否应因超时回收。
    #[must_use]
    pub fn should_recycle(&self, connection: IdleConnection, now: Instant) -> bool {
        now.duration_since(connection.last_used_at) >= self.idle_timeout
    }

    /// 计算每个账户超出空闲上限的连接数量。
    #[must_use]
    pub fn excess_idle_counts(&self, connections: &[IdleConnection]) -> HashMap<AccountId, usize> {
        let mut counts = HashMap::<AccountId, usize>::new();
        for connection in connections {
            *counts.entry(connection.account_id).or_insert(0) += 1;
        }
        counts
            .into_iter()
            .filter_map(|(account_id, count)| {
                count
                    .checked_sub(self.max_idle_per_account)
                    .filter(|excess| *excess > 0)
                    .map(|excess| (account_id, excess))
            })
            .collect()
    }
}

fn running_counts(in_flight: &[SyncInFlight]) -> HashMap<AccountId, usize> {
    let mut counts = HashMap::new();
    for task in in_flight {
        *counts.entry(task.account_id).or_insert(0) += 1;
    }
    counts
}

fn sync_priority_score(candidate: SyncFolderCandidate) -> u8 {
    let base = match candidate.priority {
        SyncFolderPriority::Other => 0,
        SyncFolderPriority::Subscribed => 1,
        SyncFolderPriority::Special => 5,
        SyncFolderPriority::Active => 13,
    };
    base + u8::from(candidate.pending) * 2
}

#[cfg(test)]
mod tests {
    use super::*;
    use uuid::Uuid;

    #[test]
    fn active_folders_win_global_slots() {
        let account = Uuid::new_v4();
        let active = Uuid::new_v4();
        let normal = Uuid::new_v4();
        let policy = SyncSchedulerPolicy {
            max_global_concurrent: 1,
            max_per_account_concurrent: 3,
        };

        let batch = policy.plan_batch(
            &[
                SyncFolderCandidate {
                    account_id: account,
                    folder_id: normal,
                    priority: SyncFolderPriority::Subscribed,
                    pending: true,
                },
                SyncFolderCandidate {
                    account_id: account,
                    folder_id: active,
                    priority: SyncFolderPriority::Active,
                    pending: true,
                },
            ],
            &[],
        );

        assert_eq!(batch[0].folder_id, active);
    }

    #[test]
    fn scheduler_respects_global_and_per_account_limits() {
        let account_a = Uuid::new_v4();
        let account_b = Uuid::new_v4();
        let policy = SyncSchedulerPolicy {
            max_global_concurrent: 3,
            max_per_account_concurrent: 1,
        };

        let batch = policy.plan_batch(
            &[
                candidate(account_a, true),
                candidate(account_a, true),
                candidate(account_b, true),
                candidate(account_b, true),
            ],
            &[],
        );

        assert_eq!(batch.len(), 2);
        assert_eq!(
            batch
                .iter()
                .map(|assignment| assignment.account_id)
                .collect::<HashSet<_>>()
                .len(),
            2
        );
    }

    #[test]
    fn scheduler_does_not_duplicate_in_flight_folder() {
        let account = Uuid::new_v4();
        let folder = Uuid::new_v4();
        let policy = SyncSchedulerPolicy::default();

        assert!(
            policy
                .plan_batch(
                    &[SyncFolderCandidate {
                        account_id: account,
                        folder_id: folder,
                        priority: SyncFolderPriority::Active,
                        pending: true,
                    }],
                    &[SyncInFlight {
                        account_id: account,
                        folder_id: folder,
                    }],
                )
                .is_empty()
        );
    }

    #[test]
    fn connection_pool_recycles_idle_and_counts_excess() {
        let account = Uuid::new_v4();
        let policy = ConnectionPoolPolicy {
            max_idle_per_account: 1,
            idle_timeout: Duration::from_mins(5),
        };
        let now = Instant::now();
        let old = IdleConnection {
            account_id: account,
            last_used_at: now
                .checked_sub(Duration::from_secs(301))
                .expect("time subtracts"),
        };
        let fresh = IdleConnection {
            account_id: account,
            last_used_at: now,
        };

        assert!(policy.should_recycle(old, now));
        assert!(!policy.should_recycle(fresh, now));
        assert_eq!(
            policy.excess_idle_counts(&[old, fresh]),
            HashMap::from([(account, 1)])
        );
    }

    fn candidate(account_id: AccountId, pending: bool) -> SyncFolderCandidate {
        SyncFolderCandidate {
            account_id,
            folder_id: Uuid::new_v4(),
            priority: SyncFolderPriority::Subscribed,
            pending,
        }
    }
}

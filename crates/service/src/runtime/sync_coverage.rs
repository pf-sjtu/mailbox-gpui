//! 单次同步范围和账户头可呈现的连接状态。
use super::{AccountSyncReportDto, authentication_rejected, stable_error_code};
use serde::Serialize;
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
/// 本轮同步的连接状态。
pub enum SyncConnection {
    /// 已连接，或错误仅发生于文件夹操作。
    #[default]
    Normal,
    /// 无法与服务端建立或维持连接。
    Offline,
    /// 需要重新认证。
    NeedsAuth,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
/// 文件夹的结果和稳定诊断码。
pub struct SyncFolderScope {
    /// 文件夹标识。服务端尚未发现时可为空。
    pub id: String,
    /// 本次同步所用名称。
    pub name: String,
    /// 失败时的诊断码，单纯延后时为空。
    pub error_code: Option<String>,
}

#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
/// 账户最近可核对的同步范围。
pub struct SyncCoverage {
    /// 已完成的文件夹。
    pub completed: Vec<SyncFolderScope>,
    /// 失败或未执行、等待重试的文件夹。
    pub retry: Vec<SyncFolderScope>,
    /// 最近有文件夹完成的时间，Unix 秒。
    pub last_success_at_epoch_secs: Option<i64>,
    /// 连接状态。
    pub connection: SyncConnection,
    /// 能否继续访问本机缓存。
    pub cache_readable: bool,
}

impl SyncCoverage {
    pub(super) fn from_round(
        result: &Result<AccountSyncReportDto, String>,
        prior_results: Option<&AccountSyncReportDto>,
        requested: &[(String, String)],
        finished_at: i64,
        cache_readable: bool,
    ) -> Self {
        let mut coverage = Self {
            cache_readable,
            ..Self::default()
        };
        let error = result.as_ref().err().map(String::as_str);
        coverage.connection = connection(error);
        let folder_error = error.map(stable_error_code);
        let mut retry: BTreeMap<_, _> = requested
            .iter()
            .map(|(id, name)| {
                (
                    id.clone(),
                    SyncFolderScope {
                        id: id.clone(),
                        name: name.clone(),
                        error_code: folder_error.clone(),
                    },
                )
            })
            .collect();
        let mut completed = BTreeMap::new();
        for folder in result
            .as_ref()
            .ok()
            .or(prior_results)
            .into_iter()
            .flat_map(|report| &report.folders)
        {
            let outcome = SyncFolderScope {
                id: folder.folder_id.clone(),
                name: requested
                    .iter()
                    .find(|(id, _)| *id == folder.folder_id)
                    .map_or_else(|| folder.name.clone(), |(_, path)| path.clone()),
                error_code: folder.error.as_deref().map(stable_error_code),
            };
            let key = folder_key(&outcome).to_owned();
            if outcome.error_code.is_some() {
                completed.remove(&key);
                retry.insert(key, outcome);
            } else {
                retry.remove(&key);
                completed.insert(key, outcome);
            }
        }
        coverage.completed = completed.into_values().collect();
        coverage.retry = retry.into_values().collect();
        coverage.last_success_at_epoch_secs =
            (!coverage.completed.is_empty()).then_some(finished_at);
        coverage
    }

    /// 保留本轮未覆盖的状态，仅更新本轮实际尝试的文件夹。
    pub fn merge(&mut self, latest: Self) {
        for folder in latest.completed {
            self.retry
                .retain(|item| folder_key(item) != folder_key(&folder));
            self.completed
                .retain(|item| folder_key(item) != folder_key(&folder));
            self.completed.push(folder);
        }
        for folder in latest.retry {
            self.completed
                .retain(|item| folder_key(item) != folder_key(&folder));
            self.retry
                .retain(|item| folder_key(item) != folder_key(&folder));
            self.retry.push(folder);
        }
        self.connection = latest.connection;
        self.cache_readable = latest.cache_readable;
        self.last_success_at_epoch_secs = self
            .last_success_at_epoch_secs
            .max(latest.last_success_at_epoch_secs);
    }
}

fn folder_key(folder: &SyncFolderScope) -> &str {
    if folder.id.is_empty() {
        &folder.name
    } else {
        &folder.id
    }
}

fn connection(error: Option<&str>) -> SyncConnection {
    let Some(error) = error else {
        return SyncConnection::Normal;
    };
    if authentication_rejected(error) {
        return SyncConnection::NeedsAuth;
    }
    let lower = error.to_ascii_lowercase();
    if [
        "network is unreachable",
        "network unavailable",
        "network unreachable",
        "no route to host",
        "connection refused",
        "failed to connect",
        "connection reset",
        "dns error",
        "os error 10051",
        "os error 10060",
        "os error 10061",
        "os error 11001",
    ]
    .iter()
    .any(|word| lower.contains(word))
    {
        SyncConnection::Offline
    } else {
        SyncConnection::Normal
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sync_commands::FolderSyncReportDto;

    fn folder(id: &str, error: Option<&str>) -> FolderSyncReportDto {
        FolderSyncReportDto {
            folder_id: id.into(),
            name: id.into(),
            inserted: 0,
            skipped_existing: 0,
            uidvalidity_reset: false,
            error: error.map(str::to_owned),
            imap_reconciliation: None,
        }
    }

    fn report(folders: Vec<FolderSyncReportDto>) -> AccountSyncReportDto {
        AccountSyncReportDto {
            account_id: "account".into(),
            folders_synced: 1,
            total_inserted: 0,
            folders,
        }
    }

    #[test]
    fn reports_exact_completed_failed_and_deferred_folders() {
        let plan = [
            ("a".into(), "Inbox".into()),
            ("b".into(), "Archive/Research".into()),
            ("c".into(), "Other".into()),
        ];
        let round = Ok(report(vec![
            folder("a", None),
            folder("b", Some("SYNC_TIMEOUT")),
        ]));
        let scope = SyncCoverage::from_round(&round, None, &plan, 42, true);
        assert_eq!(scope.completed[0].name, "Inbox");
        assert_eq!(scope.retry[0].name, "Archive/Research");
        assert_eq!(scope.retry[0].error_code.as_deref(), Some("SYNC_TIMEOUT"));
        assert_eq!(scope.retry[1].error_code, None);
        assert_eq!(scope.last_success_at_epoch_secs, Some(42));
    }

    #[test]
    fn keeps_last_success_and_retry_during_an_unrelated_success() {
        let plan = [
            ("a".into(), "Inbox".into()),
            ("b".into(), "Archive/Research".into()),
        ];
        let mut scope = SyncCoverage::from_round(
            &Ok(report(vec![
                folder("a", None),
                folder("b", Some("SYNC_TIMEOUT")),
            ])),
            None,
            &plan,
            42,
            true,
        );
        let offline = Err("network is unreachable".into());
        scope.merge(SyncCoverage::from_round(&offline, None, &[], 43, true));
        assert_eq!(scope.connection, SyncConnection::Offline);
        assert_eq!(scope.last_success_at_epoch_secs, Some(42));
        assert!(scope.cache_readable);
        scope.merge(SyncCoverage::from_round(
            &Ok(report(vec![folder("a", None)])),
            None,
            &plan[..1],
            44,
            true,
        ));
        assert_eq!(scope.retry[0].id, "b");
        assert_eq!(scope.last_success_at_epoch_secs, Some(44));
        scope.merge(SyncCoverage::from_round(
            &Ok(report(vec![folder("b", None)])),
            None,
            &plan[1..],
            45,
            true,
        ));
        assert!(scope.retry.is_empty());
        assert_eq!(scope.completed.len(), 2);
    }

    #[test]
    fn authentication_and_connection_are_independent_of_cache() {
        let scope = SyncCoverage::from_round(&Err("401 Unauthorized".into()), None, &[], 42, false);
        assert_eq!(scope.connection, SyncConnection::NeedsAuth);
        assert!(!scope.cache_readable);
        assert_eq!(scope.last_success_at_epoch_secs, None);
        assert_eq!(
            connection(Some("folder fetch timed out")),
            SyncConnection::Normal
        );
    }
}

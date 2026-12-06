use super::*;

pub(crate) const QUEUE_CAPACITY: usize = 32;
pub(crate) const RUN_HISTORY: usize = 100;
/// 后台网络并发上限（收信、写回回放、账户验证、AI 正文拉取）。
pub(crate) const NETWORK_BACKGROUND_PERMITS: usize = 6;
/// 前台网络并发上限（用户点开的正文、手动发信）：独立池，避免被后台收信饿死。
pub(crate) const NETWORK_FOREGROUND_PERMITS: usize = 2;
/// 单任务预算的固定部分：登录 + 凭据刷新 + 目录发现 + 收尾余量。
pub(crate) const SYNC_BUDGET_BASE: Duration = Duration::from_secs(45);
/// 单任务预算上限：坏账号不能长期占住账户槽。
pub(crate) const SYNC_BUDGET_MAX: Duration = Duration::from_mins(10);
/// 预算耗尽后「未上报」文件夹的再试间隔（不算失败，不进 10min 退避）。
pub(crate) const DEFERRED_FOLDER_DELAY: Duration = Duration::from_secs(15);
pub(crate) static SUPERVISOR: OnceLock<Supervisor> = OnceLock::new();
pub(crate) static LANES: OnceLock<Mutex<HashMap<Uuid, Arc<Semaphore>>>> = OnceLock::new();
/// 前台账户 lane：与后台收信/回写互不阻塞，避免「点开邮件等整轮同步」。
pub(crate) static LANES_FOREGROUND: OnceLock<Mutex<HashMap<Uuid, Arc<Semaphore>>>> =
    OnceLock::new();
pub(crate) static NETWORK: OnceLock<Arc<Semaphore>> = OnceLock::new();
pub(crate) static NETWORK_FOREGROUND: OnceLock<Arc<Semaphore>> = OnceLock::new();
pub(crate) static NEXT_DISCOVERY: OnceLock<Mutex<HashMap<Uuid, Instant>>> = OnceLock::new();
pub(crate) type ScheduleKey = (Uuid, Option<Uuid>);
pub(crate) static NEXT_DUE: OnceLock<Mutex<HashMap<ScheduleKey, Instant>>> = OnceLock::new();
pub(crate) static FAILURES: OnceLock<Mutex<HashMap<ScheduleKey, u32>>> = OnceLock::new();

pub(crate) struct JobControl {
    pub(crate) id: Uuid,
    pub(crate) cancelled: AtomicBool,
    pub(crate) changed: Notify,
}

/// 运行快照。
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RunSnapshot {
    /// 运行标识。
    pub run_id: String,
    /// 账户标识。
    pub account_id: String,
    /// 文件夹标识。
    pub folder_id: Option<String>,
    /// 范围。
    pub scope: String,
    /// 收件箱同步状态。
    pub inbox_status: Option<String>,
    /// 状态。
    pub status: String,
    /// 阶段。
    pub phase: String,
    /// 错误信息。
    pub error: Option<String>,
    /// 错误码。
    pub error_code: Option<String>,
    /// 新增。
    pub inserted: usize,
    /// 入队时间（Unix 秒）。
    pub queued_at_epoch_secs: i64,
    /// 开始时间（Unix 秒）。
    pub started_at_epoch_secs: i64,
    /// 结束时间（Unix 秒）。
    pub finished_at_epoch_secs: Option<i64>,
    /// 已上报的实际同步范围。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub coverage: Option<SyncCoverage>,
}

pub(crate) struct Job {
    pub(crate) request: AccountSyncRequestDto,
    pub(crate) control: Arc<JobControl>,
    pub(crate) result: Option<oneshot::Sender<Result<AccountSyncReportDto, String>>>,
    pub(crate) priority: u8,
    pub(crate) queued_at: Instant,
    pub(crate) trigger: JobTrigger,
    pub(crate) remaining_folders: VecDeque<Uuid>,
    pub(crate) aggregate: Option<AccountSyncReportDto>,
    pub(crate) split_attempted: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum JobTrigger {
    Manual,
    Automatic,
}

pub(crate) struct JobCompletion {
    pub(crate) account: Uuid,
    pub(crate) continuation: Option<Job>,
}

pub(crate) struct RunEntry {
    pub(crate) snapshot: RunSnapshot,
    pub(crate) key: String,
    pub(crate) control: Arc<JobControl>,
    pub(crate) automatic: bool,
}

pub(crate) struct Supervisor {
    pub(crate) sender: mpsc::Sender<Job>,
    pub(crate) runs: Mutex<VecDeque<RunEntry>>,
    pub(crate) app: AppHost,
}

/// 运行时快照。
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RuntimeSnapshot {
    /// `runs`。
    pub runs: Vec<RunSnapshot>,
    /// 活动连接。
    pub active_connections: usize,
    /// 后台连接容量。
    pub background_connection_capacity: usize,
    /// 队列中的待处理任务数。
    pub queue_depth: usize,
    /// 后台任务活动记录。
    pub worker_activity: Vec<super::worker_telemetry::WorkerActivity>,
}

/// `cancel`请求参数。
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CancelRequest {
    /// 运行标识。
    #[serde(alias = "run_id")]
    pub run_id: String,
}

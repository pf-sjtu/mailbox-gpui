//! 桌面宿主、应用事件和后台任务的运行边界。

use crate::{
    dtos::{AiTriageStatusDto, MessageAiSummaryDto},
    message::compose_attachment::picker::PickProgress,
    runtime::RunSnapshot,
    sync_commands::SyncProgressEventDto,
};
use mailbox_core::AppPaths;
use std::{
    future::Future,
    sync::{Arc, OnceLock},
};
use tokio::{
    runtime::{Handle, Runtime, RuntimeFlavor},
    sync::{broadcast, mpsc},
    task::JoinHandle,
};
use uuid::Uuid;

/// 应用向桌面宿主发布的事件。
#[derive(Clone)]
pub enum AppEvent {
    /// 本地发件箱状态已变化。
    OutboxChanged,
    /// 同步结果已提交。
    SyncCompleted(RunSnapshot),
    /// 同步阶段或进度已更新。
    SyncProgress(SyncProgressEventDto),
    /// 文件夹层级的服务器操作已确认或转入核验。
    FolderHierarchyChanged {
        /// `Some(true)` 为成功，`Some(false)` 为已确认拒绝，`None` 为远端结果待核验。
        synced: Option<bool>,
    },
    /// 远端邮件移动已确认、被拒绝或进入核验。
    MessageMoveResolved {
        /// 持久化 outbox 操作标识。
        operation_id: Uuid,
        /// 服务器已确认移动。
        confirmed: bool,
        /// 已确认拒绝时的服务端错误。`None` 表示等待同步核验。
        rejection: Option<String>,
    },
    /// 新邮件通知已处理。
    MailNew(MailNewEventDto),
    /// 有待消费的通知点击目标。
    NotificationOpenPending,
    /// 邮件 AI 摘要已更新。
    AiMessageSummary(MessageAiSummaryDto),
    /// 已知 AI 任务的状态变更。
    AiJobChanged(Uuid),
    /// 分诊流水线状态已更新。
    AiTriageStatus(AiTriageStatusDto),
    /// 应用已锁定。
    SystemAppLocked,
    /// Agent 请求由桌面用户审批。
    AgentConfirmRequested(Uuid),
    /// 确认队列发生变化。
    AgentConfirmChanged,
    /// Agent 接口产生新的审计记录。
    AgentAuditChanged,
    /// 请求工作区用同一个代次确认可以回收隐藏主窗。
    WorkspaceRecycleRequested(u64),
    /// 稍后处理的邮件已到期。
    MailSnoozeDue {
        /// 到期邮件的标识。
        message_ids: Vec<String>,
    },
    /// 定时发送任务状态变更。
    MailScheduledSend {
        /// 定时任务标识。
        scheduled_send_id: String,
        /// 冻结草稿的标识。
        draft_message_id: String,
        /// 定时发送状态。
        status: String,
        /// 最近一次失败原因。
        last_error: Option<String>,
    },
}

/// 已处理的新邮件通知。
#[derive(Clone, Debug, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MailNewEventDto {
    /// 邮件所属账户。
    pub account_id: Uuid,
    /// 邮件所在文件夹。
    pub folder_id: Uuid,
    /// 收到的邮件。
    pub message_id: Uuid,
    /// 仅计数通知的模式标记。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mode: Option<&'static str>,
    /// 仅计数通知贡献的数量。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub count: Option<u32>,
}

/// 操作桌面宿主的回调。实现负责将窗口操作投递到 UI 线程，并防止阻塞后台任务。
pub trait HostCallbacks: Send + Sync {
    /// 显示或重建主窗口，并使其获得焦点。
    fn show_or_recreate_main_window(&self) {}

    /// 隐藏主窗口。
    fn hide_main_window(&self) {}

    /// 回收指定代次的隐藏主窗口。执行前通过 `tray::hidden_main_window_can_be_destroyed` 复核代次。
    fn destroy_hidden_main_window(&self, _generation: u64) {}

    /// 返回主窗口当前是否可见。
    fn is_main_window_visible(&self) -> bool {
        false
    }

    /// 请求应用正常退出。
    fn request_quit(&self) {}

    /// 返回原生文件对话框的 Windows 所属窗口句柄。
    fn owner_hwnd(&self) -> Option<isize> {
        None
    }

    /// 接收应用事件。回调可能在后台线程调用。
    fn on_event(&self, _event: &AppEvent) {}
}

/// 命令行、测试或服务模式的空窗口实现。
#[derive(Default)]
pub struct HeadlessHostCallbacks;

impl HostCallbacks for HeadlessHostCallbacks {}

/// 可跨线程克隆的应用宿主。
#[derive(Clone)]
pub struct AppHost {
    events: broadcast::Sender<AppEvent>,
    runtime: Handle,
    callbacks: Arc<dyn HostCallbacks>,
}

impl AppHost {
    /// 使用宿主持有的 Tokio 运行时及桌面回调创建应用宿主。
    #[must_use]
    pub fn new(runtime: Handle, callbacks: Arc<dyn HostCallbacks>) -> Self {
        let (events, _) = broadcast::channel(256);
        Self {
            events,
            runtime,
            callbacks,
        }
    }

    /// 创建无桌面窗口的宿主。
    #[must_use]
    pub fn headless() -> Self {
        Self::new(runtime_handle(), Arc::new(HeadlessHostCallbacks))
    }

    /// 广播事件并通知宿主。没有订阅者时仍调用宿主回调。
    pub fn emit(&self, event: AppEvent) {
        self.callbacks.on_event(&event);
        let _ = self.events.send(event);
    }

    /// 从当前时点开始订阅应用事件。落后时应重新拉取当前状态。
    #[must_use]
    pub fn subscribe(&self) -> broadcast::Receiver<AppEvent> {
        self.events.subscribe()
    }

    /// 取得宿主的 Tokio 运行时句柄。
    #[must_use]
    pub const fn runtime_handle(&self) -> &Handle {
        &self.runtime
    }

    /// 访问宿主的窗口与通知回调。
    #[must_use]
    pub fn callbacks(&self) -> &dyn HostCallbacks {
        self.callbacks.as_ref()
    }
}

static HOST_RUNTIME: OnceLock<Handle> = OnceLock::new();
static FALLBACK_RUNTIME: OnceLock<Runtime> = OnceLock::new();

/// 注册应用运行时。进程中首次注册生效，宿主须保持运行时存活。
pub fn init_runtime(handle: Handle) {
    let _ = HOST_RUNTIME.set(handle);
}

/// 取得宿主、调用者或共享多线程 Tokio 运行时的句柄。
///
/// # Panics
///
/// 系统无法创建共享运行时时会 panic。
#[must_use]
pub fn runtime_handle() -> Handle {
    HOST_RUNTIME
        .get()
        .cloned()
        .or_else(|| Handle::try_current().ok())
        .unwrap_or_else(|| {
            FALLBACK_RUNTIME
                .get_or_init(|| Runtime::new().expect("无法创建 Mailbox Tokio 运行时"))
                .handle()
                .clone()
        })
}

/// 把可跨线程的 future 调度到应用运行时。
pub fn spawn<F>(future: F) -> JoinHandle<F::Output>
where
    F: Future + Send + 'static,
    F::Output: Send + 'static,
{
    runtime_handle().spawn(future)
}

/// 把阻塞操作调度到应用运行时的阻塞线程池。
pub fn spawn_blocking<F, T>(work: F) -> JoinHandle<T>
where
    F: FnOnce() -> T + Send + 'static,
    T: Send + 'static,
{
    runtime_handle().spawn_blocking(work)
}

/// 在同步入口执行一个 future。
///
/// # Panics
///
/// 在单线程 Tokio 运行时内同步等待会 panic。异步入口应直接 await。
pub fn block_on<F: Future>(future: F) -> F::Output {
    let handle = runtime_handle();
    if Handle::try_current()
        .is_ok_and(|current| current.runtime_flavor() == RuntimeFlavor::MultiThread)
    {
        tokio::task::block_in_place(|| handle.block_on(future))
    } else {
        handle.block_on(future)
    }
}

/// 解析当前用户的 Mailbox 资料目录。
///
/// # Errors
///
/// 无法定位用户目录时返回配置错误。
pub fn app_paths() -> Result<AppPaths, String> {
    AppPaths::default_paths().map_err(|error| error.to_string())
}

/// 带媒体类型的二进制结果。
#[derive(Debug)]
pub struct BinaryPayload {
    /// 原始内容。
    pub bytes: Vec<u8>,
    /// MIME 媒体类型。
    pub content_type: String,
}

/// 撰写附件选择器向宿主回报导入进度的通道。
pub type PickProgressSender = mpsc::UnboundedSender<PickProgress>;

//! Windows 网络/恢复事件与文件选择器。业务 crate 通过安全接口访问系统能力。
#[cfg(any(windows, test))]
use std::sync::{Mutex, mpsc::SyncSender};

/// 可用于唤醒后台调度的原生恢复信号。
#[derive(Debug, PartialEq, Eq)]
pub enum RecoveryEvent {
    /// IP 接口新增或配置变化（不表示已证实互联网可达）。
    NetworkChanged,
    /// 系统恢复运行。
    Resumed,
}

#[cfg(any(windows, test))]
struct EventSink(Mutex<Option<SyncSender<RecoveryEvent>>>);

#[cfg(any(windows, test))]
impl EventSink {
    fn new(sender: SyncSender<RecoveryEvent>) -> Self {
        Self(Mutex::new(Some(sender)))
    }

    fn close(&self) {
        // 关闭发生在普通线程；等待正在 try_send 的短临界区结束后移除 sender。
        let mut sender = self
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        sender.take();
    }

    fn enqueue(&self, event: RecoveryEvent) {
        // 系统回调绝不等待关闭线程或其他回调，也不在锁外保留 sender 副本。
        if let Ok(sender) = self.0.try_lock()
            && let Some(sender) = sender.as_ref()
        {
            let _ = sender.try_send(event);
        }
    }
    fn network(&self, kind: i32) {
        if matches!(kind, 0 | 1) {
            self.enqueue(RecoveryEvent::NetworkChanged);
        }
    }
    fn power(&self, kind: u32) {
        if matches!(kind, 7 | 18) {
            self.enqueue(RecoveryEvent::Resumed);
        }
    }
}

#[cfg(windows)]
mod native;
#[cfg(windows)]
pub use native::{Monitor, pick_files};
#[cfg(windows)]
pub use native::{StartupFolderEntry, startup_folder_executables};
#[cfg(windows)]
pub use native::{StartupTaskEntry, StartupTaskInventory, startup_task_executables};

#[cfg(windows)]
pub use native::{process_has_image_name, tcp_listeners, terminate_process_with_image_name};

#[cfg(windows)]
pub use native::register_toast_shortcut;

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::{TryRecvError, sync_channel};

    #[cfg(windows)]
    #[test]
    fn native_tcp_listeners_include_loopback_process_and_port() {
        use std::net::TcpListener;

        let ipv4 = TcpListener::bind("127.0.0.1:0").expect("IPv4 回环监听");
        let ipv6 = TcpListener::bind("[::1]:0").expect("IPv6 回环监听");
        let listeners = tcp_listeners();
        for listener in [&ipv4, &ipv6] {
            let port = listener.local_addr().expect("本地监听地址").port();
            assert!(listeners.contains(&(std::process::id(), port)));
        }
    }

    #[cfg(windows)]
    #[test]
    fn native_process_identity_matches_image_and_rejects_other_image() {
        let exe = std::env::current_exe().expect("当前测试程序路径");
        let name = exe.file_name().expect("当前测试程序名称");
        let pid = std::process::id();
        assert!(process_has_image_name(pid, name));
        let other = std::ffi::OsStr::new("different-image.exe");
        assert!(!process_has_image_name(pid, other));
        assert!(!terminate_process_with_image_name(pid, other));
    }

    #[test]
    fn native_recovery_filters_events_without_a_webview() {
        let (tx, rx) = sync_channel(4);
        let sink = EventSink::new(tx);
        sink.network(2); // MibDeleteInstance
        sink.network(3); // MibInitialNotification
        sink.power(4); // PBT_APMSUSPEND
        assert_eq!(rx.try_recv(), Err(TryRecvError::Empty));
        sink.network(0); // MibParameterNotification
        sink.network(1); // MibAddInstance
        sink.power(7); // PBT_APMRESUMESUSPEND
        sink.power(18); // PBT_APMRESUMEAUTOMATIC
        assert_eq!(
            rx.try_iter().collect::<Vec<_>>(),
            vec![
                RecoveryEvent::NetworkChanged,
                RecoveryEvent::NetworkChanged,
                RecoveryEvent::Resumed,
                RecoveryEvent::Resumed,
            ]
        );
    }

    #[test]
    fn callback_queue_is_bounded_and_shutdown_is_harmless() {
        let (tx, rx) = sync_channel(1);
        let sink = EventSink::new(tx);
        for _ in 0..10_000 {
            sink.network(0);
        }
        assert_eq!(rx.try_iter().count(), 1);
        drop(rx);
        sink.power(18);
    }

    #[test]
    fn late_callback_after_teardown_cannot_retain_or_enqueue_sender() {
        let (tx, rx) = sync_channel(1);
        let sink = EventSink::new(tx);
        sink.close();
        // 模拟系统已排队、在注销返回后才开始执行的相关回调。
        sink.network(0);
        sink.power(18);
        assert_eq!(rx.try_recv(), Err(TryRecvError::Disconnected));
    }

    #[test]
    fn callback_does_not_wait_for_context_lock() {
        let (tx, rx) = sync_channel(1);
        let sink = EventSink::new(tx);
        let _guard = sink.0.lock().expect("context lock");
        sink.network(0);
        sink.power(18);
        assert_eq!(rx.try_recv(), Err(TryRecvError::Empty));
    }
}

#[cfg(windows)]
mod titlebar;

#[cfg(windows)]
pub use titlebar::set_titlebar_theme;

/// 在其他平台保留系统标题栏配色。
#[cfg(not(windows))]
pub fn set_titlebar_theme(_: isize, _: bool, _: u32, _: u32) {}

// 仅此模块承载 Windows FFI；应用及其他业务 crate 继续 forbid(unsafe_code)。
#![allow(unsafe_code)]

mod dialog;
pub use dialog::pick_files;

mod startup_folders;
pub use startup_folders::{StartupFolderEntry, startup_folder_executables};

mod startup_tasks;
pub use startup_tasks::{StartupTaskEntry, StartupTaskInventory, startup_task_executables};

mod process;
pub use process::{process_has_image_name, tcp_listeners, terminate_process_with_image_name};

mod toast;
pub use toast::register_toast_shortcut;

use super::{EventSink, RecoveryEvent};
use std::{
    ffi::c_void,
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::SyncSender,
    },
};
use windows::Win32::{
    Foundation::{ERROR_ALREADY_EXISTS, HANDLE},
    NetworkManagement::IpHelper::{
        CancelMibChangeNotify2, MIB_IPINTERFACE_ROW, MIB_NOTIFICATION_TYPE, NotifyIpInterfaceChange,
    },
    Networking::WinSock::AF_UNSPEC,
    System::Power::{
        DEVICE_NOTIFY_SUBSCRIBE_PARAMETERS, HPOWERNOTIFY, PowerRegisterSuspendResumeNotification,
        PowerUnregisterSuspendResumeNotification,
    },
    UI::WindowsAndMessaging::DEVICE_NOTIFY_CALLBACK,
};

static REGISTERED: AtomicBool = AtomicBool::new(false);

/// 持有系统注册；必须在非回调线程销毁，且不依赖任何窗口。
pub struct Monitor {
    network: HANDLE,
    power: HPOWERNOTIFY,
    sink: &'static EventSink,
}

impl Monitor {
    /// 注册 IP 接口变化与电源恢复回调。回调只写调用方的有界队列。
    ///
    /// # Errors
    /// 每个进程仅允许尝试注册一次；重复调用返回 `ERROR_ALREADY_EXISTS`，
    /// 不替换既有注册。系统注册失败保留原始错误码，已注册项自动注销。
    pub fn register(sender: SyncSender<RecoveryEvent>) -> Result<Self, u32> {
        if REGISTERED
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            return Err(ERROR_ALREADY_EXISTS.0);
        }
        // 系统注销没有公开的回调 drain 契约。每进程至多保留这一组小对象，
        // 即使注销成功，迟到回调也仍可安全读取已关闭的上下文。
        let sink = Box::leak(Box::new(EventSink::new(sender)));
        let context = std::ptr::from_ref(&*sink).cast::<c_void>();
        let subscription = Box::leak(Box::new(DEVICE_NOTIFY_SUBSCRIBE_PARAMETERS {
            Callback: Some(power_callback),
            Context: context.cast_mut(),
        }));
        let recipient = HANDLE(std::ptr::from_ref(&*subscription).cast_mut().cast());
        let mut monitor = Self {
            network: HANDLE::default(),
            power: HPOWERNOTIFY::default(),
            sink,
        };
        // SAFETY: context retains a stable address for the entire process lifetime;
        // initial notification is disabled, no OS row pointer is retained.
        let status = unsafe {
            NotifyIpInterfaceChange(
                AF_UNSPEC,
                Some(network_callback),
                Some(context),
                false,
                &raw mut monitor.network,
            )
        };
        if status.0 != 0 {
            return Err(status.0);
        }
        let mut power = std::ptr::null_mut();
        // SAFETY: subscription and callback context remain allocated for process lifetime.
        let status = unsafe {
            PowerRegisterSuspendResumeNotification(
                DEVICE_NOTIFY_CALLBACK,
                recipient,
                &raw mut power,
            )
        };
        if status.0 != 0 {
            return Err(status.0);
        }
        monitor.power = HPOWERNOTIFY(power as isize);
        Ok(monitor)
    }
}

impl Drop for Monitor {
    fn drop(&mut self) {
        // 必须先移除 Sender，再注销；此前开始的入队已结束，迟到回调只会读到 None。
        self.sink.close();
        // SAFETY: registration handles belong exclusively to this monitor. Callbacks
        // never wait on this thread; cancellation occurs outside their context.
        if !self.network.is_invalid() {
            let status = unsafe { CancelMibChangeNotify2(self.network) };
            if status.0 != 0 {
                eprintln!("[windows-events] network unregister failed: {}", status.0);
            }
        }
        if self.power.0 != 0 {
            let status = unsafe { PowerUnregisterSuspendResumeNotification(self.power) };
            if status.0 != 0 {
                eprintln!("[windows-events] power unregister failed: {}", status.0);
            }
        }
    }
}

unsafe extern "system" fn network_callback(
    context: *const c_void,
    _row: *const MIB_IPINTERFACE_ROW,
    kind: MIB_NOTIFICATION_TYPE,
) {
    // SAFETY: context remains allocated even after successful or failed unregistration.
    if let Some(sink) = unsafe { context.cast::<EventSink>().as_ref() } {
        sink.network(kind.0);
    }
}

unsafe extern "system" fn power_callback(
    context: *const c_void,
    kind: u32,
    _setting: *const c_void,
) -> u32 {
    // SAFETY: same stable EventSink context as the network registration.
    if let Some(sink) = unsafe { context.cast::<EventSink>().as_ref() } {
        sink.power(kind);
    }
    0
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::sync_channel;

    #[test]
    fn windows_callbacks_only_enqueue_relevant_events() {
        let (sender, receiver) = sync_channel(2);
        let sink = EventSink::new(sender);
        let context = std::ptr::from_ref(&sink).cast::<c_void>();
        // SAFETY: synthetic callbacks run synchronously with a live context;
        // no interface data or real power state is accessed.
        unsafe {
            network_callback(context, std::ptr::null(), MIB_NOTIFICATION_TYPE(2));
            power_callback(context, 4, std::ptr::null());
            network_callback(context, std::ptr::null(), MIB_NOTIFICATION_TYPE(1));
            power_callback(context, 18, std::ptr::null());
        }
        assert_eq!(
            receiver.try_iter().collect::<Vec<_>>(),
            vec![RecoveryEvent::NetworkChanged, RecoveryEvent::Resumed,]
        );
    }

    #[test]
    fn windows_registration_and_shutdown_require_no_window() {
        use std::sync::mpsc::TryRecvError;
        let (sender, receiver) = sync_channel(1);
        let monitor = Monitor::register(sender).expect("native registration");
        let context = std::ptr::from_ref(monitor.sink).cast::<c_void>();
        let (duplicate, _) = sync_channel(1);
        assert_eq!(
            Monitor::register(duplicate).err(),
            Some(ERROR_ALREADY_EXISTS.0)
        );
        drop(monitor);
        // 丢弃关闭前可能入队的系统事件；关闭后不会保留任何 Sender。
        while receiver.try_recv().is_ok() {}
        // SAFETY: 模拟注销返回后才开始的两个系统回调；上下文仍有进程生命周期。
        unsafe {
            network_callback(context, std::ptr::null(), MIB_NOTIFICATION_TYPE(0));
            power_callback(context, 18, std::ptr::null());
        }
        assert_eq!(receiver.try_recv(), Err(TryRecvError::Disconnected));
    }
}

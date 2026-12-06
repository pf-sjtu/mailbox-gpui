//! 常驻 Rust 生命周期，独立于任何 WebView；系统回调只投递有界队列。
use mailbox_windows_events::{Monitor, RecoveryEvent};
use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread::JoinHandle,
};

static WORKER: Mutex<Option<Worker>> = Mutex::new(None);

struct Worker {
    stopping: Arc<AtomicBool>,
    wake: mpsc::SyncSender<RecoveryEvent>,
    thread: JoinHandle<()>,
}

pub(crate) fn start_native_recovery_monitor() {
    let Ok(mut worker) = WORKER.lock() else {
        return;
    };
    if worker.is_some() {
        return;
    }
    let stopping = Arc::new(AtomicBool::new(false));
    let stop = stopping.clone();
    let (sender, receiver) = mpsc::sync_channel(1);
    let wake = sender.clone();
    let thread = std::thread::Builder::new()
        .name("mailbox-network-events".into())
        .spawn(move || {
            let _monitor = match Monitor::register(sender) {
                Ok(monitor) => monitor,
                Err(code) => {
                    eprintln!("[runtime] Windows recovery registration failed: {code}");
                    return;
                }
            };
            while receiver.recv().is_ok() && !stop.load(Ordering::Acquire) {
                // 与 IPC 共用锁检查、防抖、IDLE 重建与认证退避保护。
                let _ = super::runtime_network_restored();
            }
            // Monitor 在此线程注销，回调不等待此线程持有的资源。
        });
    match thread {
        Ok(thread) => {
            *worker = Some(Worker {
                stopping,
                wake,
                thread,
            });
        }
        Err(error) => eprintln!("[runtime] Windows recovery worker failed: {error}"),
    }
}

pub(crate) fn stop_native_recovery_monitor() {
    let worker = WORKER.lock().ok().and_then(|mut worker| worker.take());
    if let Some(worker) = worker {
        worker.stopping.store(true, Ordering::Release);
        // 队列已满时原有信号足以唤醒；不等待回调或消费端释放容量。
        let _ = worker.wake.try_send(RecoveryEvent::NetworkChanged);
        let _ = worker.thread.join();
    }
}

//! 将后端请求转发到 GPUI 事件循环。

use gpui_kit::{
    AnyWindowHandle, App, AppContext, Bounds, Entity, QuitMode, WindowBounds, WindowOptions, px,
    size,
};
use mailbox_gpui::{
    actions, html_view::safe_preview, i18n::I18n, state::actions_bridge::ServiceContext,
    views::Shell,
};
use mailbox_service::{
    platform::{AppEvent, AppHost, HostCallbacks},
    tray,
};
use std::sync::{
    Arc,
    atomic::{AtomicBool, AtomicIsize, Ordering},
};
use tokio::{
    runtime::Runtime,
    sync::{broadcast, mpsc},
};

enum HostCommand {
    Show,
    Hide,
    Destroy(u64),
    Quit,
    Event(Box<AppEvent>),
}

struct GpuiHostCallbacks {
    commands: mpsc::UnboundedSender<HostCommand>,
    visible: AtomicBool,
    owner: AtomicIsize,
}

impl HostCallbacks for GpuiHostCallbacks {
    fn show_or_recreate_main_window(&self) {
        let _ = self.commands.send(HostCommand::Show);
    }
    fn hide_main_window(&self) {
        let _ = self.commands.send(HostCommand::Hide);
    }
    fn destroy_hidden_main_window(&self, generation: u64) {
        let _ = self.commands.send(HostCommand::Destroy(generation));
    }
    fn is_main_window_visible(&self) -> bool {
        self.visible.load(Ordering::Acquire)
    }
    fn request_quit(&self) {
        let _ = self.commands.send(HostCommand::Quit);
    }
    fn owner_hwnd(&self) -> Option<isize> {
        let owner = self.owner.load(Ordering::Acquire);
        (owner != 0).then_some(owner)
    }
    fn on_event(&self, event: &AppEvent) {
        // 广播用于普通数据更新。锁屏优先通过宿主通道投递，避免落后时错过。
        if matches!(event, AppEvent::SystemAppLocked) {
            let _ = self
                .commands
                .send(HostCommand::Event(Box::new(event.clone())));
        }
    }
}

pub(crate) fn run(runtime: &Runtime, i18n: I18n, defer: bool, observe_only: bool) {
    let (commands, receiver) = mpsc::unbounded_channel();
    let callbacks = Arc::new(GpuiHostCallbacks {
        commands,
        visible: AtomicBool::new(false),
        owner: AtomicIsize::new(0),
    });
    let app_host = AppHost::new(runtime.handle().clone(), callbacks.clone());
    let events = app_host.subscribe();
    mailbox_service::start_services(app_host.clone(), observe_only);
    let service = ServiceContext::new(app_host, observe_only);

    gpui_kit::application()
        .with_assets(gpui_kit::assets::AllAssets)
        .with_quit_mode(QuitMode::Explicit)
        .run(move |cx| {
            gpui_kit::init(cx);
            actions::bind_shortcuts(cx);
            let shutdown_service = service.clone();
            cx.on_app_quit(move |_| {
                let task = shutdown_service.blocking(|| {
                    let _ = safe_preview::cleanup_safe_previews();
                    mailbox_service::shutdown_services();
                });
                async move {
                    let _ = task.await;
                }
            })
            .detach();
            let tray = start_tray(i18n, &callbacks, cx);
            let mut window = MainWindow {
                handle: None,
                shell: None,
                callbacks,
                tray,
                service,
                i18n,
            };
            if (!defer || !tray) && !window.show(cx) {
                cx.quit();
                return;
            }
            listen(window, receiver, events, cx);
        });
}

struct MainWindow {
    handle: Option<AnyWindowHandle>,
    shell: Option<Entity<Shell>>,
    callbacks: Arc<GpuiHostCallbacks>,
    tray: bool,
    service: ServiceContext,
    i18n: I18n,
}

impl MainWindow {
    fn show(&mut self, cx: &mut App) -> bool {
        if let Some(handle) = self.handle
            && handle
                .update(cx, |_, window, _| window.activate_window())
                .is_ok()
        {
            self.callbacks.visible.store(true, Ordering::Release);
            return true;
        }
        let bounds = Bounds::centered(None, size(px(1240.), px(780.)), cx);
        let service = self.service.clone();
        let i18n = self.i18n;
        let tray_present = self.tray;
        let callbacks = self.callbacks.clone();
        let window = gpui_kit::open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                window_min_size: Some(size(px(480.), px(420.))),
                ..WindowOptions::default()
            },
            cx,
            |window, cx| {
                window.set_window_title("Mailbox");
                #[cfg(windows)]
                {
                    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
                    if let Ok(handle) = HasWindowHandle::window_handle(window)
                        && let RawWindowHandle::Win32(handle) = handle.as_raw()
                    {
                        callbacks.owner.store(handle.hwnd.get(), Ordering::Release);
                    }
                }
                let close_host = service.host().clone();
                window.on_window_should_close(cx, move |_, cx| {
                    if tray_present {
                        tray::hide_main_window(&close_host);
                    } else {
                        cx.quit();
                    }
                    false
                });
                cx.new(|cx| Shell::new(i18n, service, window, cx))
            },
        );
        if let Ok((handle, shell)) = window {
            self.handle = Some(handle);
            self.shell = Some(shell);
        } else {
            self.handle = None;
            self.shell = None;
        }
        self.callbacks
            .visible
            .store(self.handle.is_some(), Ordering::Release);
        self.handle.is_some()
    }

    fn dispatch(&mut self, command: HostCommand, cx: &mut App) -> bool {
        match command {
            HostCommand::Show => {
                let _ = self.show(cx);
            }
            HostCommand::Hide => {
                self.callbacks.visible.store(false, Ordering::Release);
                if let Some(handle) = self.handle {
                    if self
                        .shell
                        .as_ref()
                        .is_some_and(|shell| shell.read(cx).has_editor())
                    {
                        let _ = handle.update(cx, |_, window, _| window.minimize_window());
                    } else {
                        self.remove(cx);
                    }
                }
            }
            HostCommand::Destroy(generation) => {
                if tray::hidden_main_window_can_be_destroyed(
                    self.callbacks.is_main_window_visible(),
                    generation,
                ) && let Some(handle) = self.handle.take()
                {
                    self.callbacks.owner.store(0, Ordering::Release);
                    self.shell = None;
                    let _ = handle.update(cx, |_, window, _| window.remove_window());
                }
            }
            HostCommand::Quit => {
                cx.quit();
                return false;
            }
            HostCommand::Event(event) => self.event(Some(*event), cx),
        }
        true
    }

    fn remove(&mut self, cx: &mut App) {
        if let Some(handle) = self.handle.take() {
            self.callbacks.owner.store(0, Ordering::Release);
            let shell = self.shell.take();
            let _ = handle.update(cx, |_, window, cx| {
                if let Some(shell) = shell {
                    shell.update(cx, |shell, cx| shell.release_window(window, cx));
                }
                window.remove_window();
            });
        }
    }

    fn event(&mut self, event: Option<AppEvent>, cx: &mut App) {
        if matches!(event, Some(AppEvent::NotificationOpenPending)) {
            let _ = self.show(cx);
        }
        if let (Some(handle), Some(shell)) = (self.handle, &self.shell) {
            let _ = handle.update(cx, |_, window, cx| {
                shell.update(cx, |shell, cx| shell.event(event, window, cx));
            });
        }
    }
}

fn listen(
    mut window: MainWindow,
    mut commands: mpsc::UnboundedReceiver<HostCommand>,
    mut events: broadcast::Receiver<AppEvent>,
    cx: &mut App,
) {
    cx.spawn(async move |cx| {
        loop {
            tokio::select! {
                biased;
                command = commands.recv() => {
                    let Some(command) = command else { break; };
                    if !cx.update(|cx| window.dispatch(command, cx)) { break; }
                }
                event = events.recv() => match event {
                    Ok(AppEvent::SystemAppLocked) => {}
                    Ok(event) => { cx.update(|cx| window.event(Some(event), cx)); }
                    Err(broadcast::error::RecvError::Lagged(_)) => { cx.update(|cx| window.event(None, cx)); }
                    Err(broadcast::error::RecvError::Closed) => break,
                }
            }
        }
    }).detach();
}

#[cfg(windows)]
fn start_tray(i18n: I18n, callbacks: &Arc<GpuiHostCallbacks>, cx: &mut App) -> bool {
    use mailbox_gpui::{
        theme::{ListDensity, MailboxTheme, ThemeMode, ThemePalette},
        tray_host::{TrayEvent, TrayHost},
    };
    use std::{sync::mpsc, time::Duration};
    let (sender, events) = mpsc::channel();
    let theme = MailboxTheme::resolve(
        ThemePalette::SandGraphite,
        ThemeMode::Light,
        ListDensity::Standard,
        false,
    );
    let Ok(tray) = TrayHost::new(i18n, theme, sender) else {
        return false;
    };
    let callbacks = callbacks.clone();
    let executor = cx.background_executor().clone();
    cx.spawn(async move |_| {
        loop {
            executor.timer(Duration::from_millis(100)).await;
            tray.pump();
            for event in events.try_iter() {
                match event {
                    TrayEvent::Show => tray::request_wakeup_main_window(),
                    TrayEvent::Quit => {
                        callbacks.request_quit();
                        return;
                    }
                }
            }
        }
    })
    .detach();
    true
}

#[cfg(not(windows))]
fn start_tray(_: I18n, _: &Arc<GpuiHostCallbacks>, _: &mut App) -> bool {
    false
}

#[cfg(test)]
mod tests {
    use super::{AppEvent, GpuiHostCallbacks, HostCallbacks, HostCommand, Ordering, mpsc};

    #[test]
    fn host_callbacks_deliver_lifecycle_controls_and_prioritize_lock() {
        let (commands, mut receiver) = mpsc::unbounded_channel();
        let callbacks = GpuiHostCallbacks {
            commands,
            visible: false.into(),
            owner: 0.into(),
        };
        assert!(!callbacks.is_main_window_visible());
        assert_eq!(callbacks.owner_hwnd(), None);
        callbacks.visible.store(true, Ordering::Release);
        callbacks.owner.store(17, Ordering::Release);
        assert!(callbacks.is_main_window_visible());
        assert_eq!(callbacks.owner_hwnd(), Some(17));

        callbacks.show_or_recreate_main_window();
        callbacks.hide_main_window();
        callbacks.destroy_hidden_main_window(12);
        callbacks.on_event(&AppEvent::NotificationOpenPending);
        callbacks.on_event(&AppEvent::SystemAppLocked);
        callbacks.request_quit();
        assert!(matches!(receiver.try_recv(), Ok(HostCommand::Show)));
        assert!(matches!(receiver.try_recv(), Ok(HostCommand::Hide)));
        assert!(matches!(receiver.try_recv(), Ok(HostCommand::Destroy(12))));
        assert!(matches!(
            receiver.try_recv(),
            Ok(HostCommand::Event(event)) if matches!(*event, AppEvent::SystemAppLocked)
        ));
        assert!(matches!(receiver.try_recv(), Ok(HostCommand::Quit)));
        assert_eq!(
            receiver.try_recv().err(),
            Some(mpsc::error::TryRecvError::Empty)
        );
    }
}

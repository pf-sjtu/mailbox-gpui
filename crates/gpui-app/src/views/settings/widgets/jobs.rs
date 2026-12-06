use super::{Job, SettingsView, TaskKind};
use gpui_kit::{Context, Window};
use std::future::Future;
impl SettingsView {
    pub(in crate::views::settings) fn blocking<T: Send + 'static>(
        &mut self,
        key: &'static str,
        kind: TaskKind,
        work: impl FnOnce() -> Result<T, String> + Send + 'static,
        window: &Window,
        cx: &Context<Self>,
        apply: impl FnOnce(&mut Self, T, &mut Window, &mut Context<Self>) + 'static,
    ) {
        if self.accepts_job(key, kind) {
            self.join_job(key, kind, self.service.blocking(work), window, cx, apply);
        }
    }

    pub(in crate::views::settings) fn run<T: Send + 'static>(
        &mut self,
        key: &'static str,
        kind: TaskKind,
        work: impl Future<Output = Result<T, String>> + Send + 'static,
        window: &Window,
        cx: &Context<Self>,
        apply: impl FnOnce(&mut Self, T, &mut Window, &mut Context<Self>) + 'static,
    ) {
        if self.accepts_job(key, kind) {
            self.join_job(key, kind, self.service.run(work), window, cx, apply);
        }
    }

    fn accepts_job(&self, key: &'static str, kind: TaskKind) -> bool {
        !self.snapshot.locked
            && !self.busy(key)
            && (kind == TaskKind::Read || !self.service.observe_only())
    }

    fn join_job<T: Send + 'static>(
        &mut self,
        key: &'static str,
        kind: TaskKind,
        job: tokio::task::JoinHandle<Result<T, String>>,
        window: &Window,
        cx: &Context<Self>,
        apply: impl FnOnce(&mut Self, T, &mut Window, &mut Context<Self>) + 'static,
    ) {
        let generation = self.generation;
        let submitted = if kind == TaskKind::Save {
            self.save_values(key, cx)
        } else {
            Vec::new()
        };
        let id = uuid::Uuid::new_v4();
        self.jobs
            .insert(key, Job::Running(kind, job.abort_handle(), id));
        cx.spawn_in(window, async move |weak, cx| {
            let result = job.await;
            let _ = weak.update_in(cx, move |this, window, cx| {
                if generation != this.generation || this.snapshot.locked
                    || !matches!(this.jobs.get(key), Some(Job::Running(_, _, active)) if *active == id)
                {
                    return;
                }
                let fallback = this.local("后台操作中断", "The background operation ended unexpectedly");
                match result.unwrap_or_else(|_| Err(fallback.to_owned())) {
                    Ok(value) => {
                        this.jobs.insert(key, Job::Done(kind));
                        apply(this, value, window, cx);
                        if kind == TaskKind::Save {
                            this.form_saved(key, submitted, cx);
                            this.update_saved_time(key, window, cx);
                            this.save_completed(key, window, cx);
                        }
                    }
                    Err(error) => {
                        this.fail(key, error, cx);
                        if kind == TaskKind::Save {
                            this.save_failed(window, cx);
                        }
                    }
                }
                cx.notify();
            });
        }).detach();
    }
}

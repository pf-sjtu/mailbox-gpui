//! 系统选择器只将文件名、进度和附件句柄交给 `WebView`。
use super::{
    AppCommandErrorDto, AppError, AppResult, MAX_CHUNK_BYTES, MAX_FILE_BYTES, ensure_unlocked,
    release_restored, runtime_unlocked, stages,
};
use crate::platform::{AppHost, PickProgressSender};
use serde::{Deserialize, Serialize};
use std::{
    collections::VecDeque,
    fs::File,
    io::Read,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, MutexGuard, OnceLock,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};
use uuid::Uuid;

const PROGRESS_INTERVAL: Duration = Duration::from_millis(100);
const EARLY_CANCEL_RETENTION: Duration = Duration::from_secs(30);
const MAX_EARLY_CANCELS: usize = 64;

/// 选择附件请求参数。
#[derive(Deserialize)]
pub struct PickAttachmentsRequest {
    /// 任务标识。
    pub job_id: Uuid,
    /// 本次选择还可使用的附件字节数。
    pub remaining_bytes: usize,
    /// 标题。
    pub title: String,
}

/// 选择进度。
#[derive(Serialize)]
pub struct PickProgress {
    /// 文件名。
    pub filename: String,
    /// 大小。
    pub size: usize,
    /// 已上传。
    pub uploaded: usize,
}

/// `picked`附件。
#[derive(Serialize)]
pub struct PickedAttachment {
    /// 文件名。
    pub filename: String,
    /// 大小。
    pub size: usize,
    /// MIME类型。
    pub mime_type: String,
    /// 附件暂存标识。
    pub staged_id: Uuid,
}

/// 拒绝项附件。
#[derive(Serialize)]
pub struct RejectedAttachment {
    /// 文件名。
    pub filename: String,
    /// 原因。
    pub reason: &'static str,
}

/// 选择附件结果。
#[derive(Default, Serialize)]
pub struct PickAttachmentsResult {
    /// `attachments`。
    pub attachments: Vec<PickedAttachment>,
    /// 拒绝项。
    pub rejected: Vec<RejectedAttachment>,
}

#[derive(Default)]
struct PickJobs {
    active: Option<(Uuid, Arc<AtomicBool>)>,
    early_cancellations: VecDeque<(Uuid, Instant)>,
}

static PICK_JOBS: OnceLock<Mutex<PickJobs>> = OnceLock::new();

fn jobs() -> AppResult<MutexGuard<'static, PickJobs>> {
    PICK_JOBS
        .get_or_init(Mutex::default)
        .lock()
        .map_err(|_| pick_failed())
}

impl PickJobs {
    fn start(&mut self, id: Uuid, now: Instant) -> AppResult<Option<Arc<AtomicBool>>> {
        self.early_cancellations
            .retain(|(_, time)| now.saturating_duration_since(*time) <= EARLY_CANCEL_RETENTION);
        if let Some(index) = self
            .early_cancellations
            .iter()
            .position(|(cancelled, _)| *cancelled == id)
        {
            self.early_cancellations.remove(index);
            return Ok(None);
        }
        if self.active.is_some() {
            return Err(AppError::validation(
                "COMPOSE_ATTACHMENT_PICK_BUSY",
                "附件选择器已打开",
            ));
        }
        let cancelled = Arc::new(AtomicBool::new(false));
        self.active = Some((id, Arc::clone(&cancelled)));
        Ok(Some(cancelled))
    }

    fn cancel(&mut self, id: Uuid, now: Instant) {
        if let Some((job, flag)) = self.active.as_ref()
            && *job == id
        {
            flag.store(true, Ordering::Relaxed);
            return;
        }
        if self.early_cancellations.len() >= MAX_EARLY_CANCELS {
            self.early_cancellations.pop_front();
        }
        self.early_cancellations.push_back((id, now));
    }
}

struct PickJob {
    id: Uuid,
    cancelled: Arc<AtomicBool>,
}

impl PickJob {
    fn register(id: Uuid) -> AppResult<Option<Self>> {
        ensure_unlocked()?;
        let lock = runtime_unlocked()?;
        let result = jobs()?
            .start(id, Instant::now())?
            .map(|cancelled| Self { id, cancelled });
        drop(lock);
        Ok(result)
    }

    fn cancelled(&self) -> bool {
        self.cancelled.load(Ordering::Relaxed)
    }
}

impl Drop for PickJob {
    fn drop(&mut self) {
        if let Ok(mut jobs) = jobs()
            && jobs.active.as_ref().is_some_and(|(id, _)| *id == self.id)
        {
            jobs.active = None;
        }
    }
}

pub(super) fn cancel_on_lock() {
    if let Some(registry) = PICK_JOBS.get()
        && let Ok(jobs) = registry.lock()
        && let Some((_, flag)) = jobs.active.as_ref()
    {
        flag.store(true, Ordering::Relaxed);
    }
}

/// 取消指定附件选择和导入任务。
///
/// # Errors
///
/// 附件暂存、原生选择器或应用锁检查失败时返回结构化业务错误。
pub fn compose_attachment_cancel_pick(job_id: Uuid) -> Result<(), AppCommandErrorDto> {
    jobs()
        .map(|mut jobs| jobs.cancel(job_id, Instant::now()))
        .map_err(AppCommandErrorDto::from_app_error)
}

/// 打开系统文件选择器并逐块导入选中的附件。
///
/// # Errors
///
/// 附件暂存、原生选择器或应用锁检查失败时返回结构化业务错误。
pub async fn compose_attachment_pick(
    host: &AppHost,
    request: PickAttachmentsRequest,
    progress: PickProgressSender,
) -> Result<PickAttachmentsResult, AppCommandErrorDto> {
    pick_attachment_files(host, request, progress)
        .await
        .map_err(AppCommandErrorDto::from_app_error)
}

async fn pick_attachment_files(
    host: &AppHost,
    request: PickAttachmentsRequest,
    progress: PickProgressSender,
) -> AppResult<PickAttachmentsResult> {
    let Some(job) = PickJob::register(request.job_id)? else {
        return Ok(PickAttachmentsResult::default());
    };
    let Some(paths) = system_dialog(host.callbacks().owner_hwnd(), request.title)?
        .await
        .map_err(|_| pick_failed())??
    else {
        return Ok(PickAttachmentsResult::default());
    };
    if job.cancelled() {
        return Ok(PickAttachmentsResult::default());
    }
    let result = crate::platform::spawn_blocking(move || {
        import_selected(
            paths,
            request.remaining_bytes.min(MAX_FILE_BYTES),
            &job,
            &progress,
        )
    })
    .await
    .map_err(|_| pick_failed())?;
    match result {
        Err(AppError::Validation { code, .. }) if code == "COMPOSE_ATTACHMENT_PICK_CANCELLED" => {
            Ok(PickAttachmentsResult::default())
        }
        result => result,
    }
}

type PickReceiver = tokio::sync::oneshot::Receiver<AppResult<Option<Vec<PathBuf>>>>;

#[cfg(windows)]
fn system_dialog(owner: Option<isize>, title: String) -> AppResult<PickReceiver> {
    let owner = owner.ok_or_else(pick_failed)?;
    let (sender, receiver) = tokio::sync::oneshot::channel();
    std::thread::Builder::new()
        .name("compose-file-picker".to_owned())
        .spawn(move || {
            let result =
                mailbox_windows_events::pick_files(owner, &title).map_err(|_| pick_failed());
            let _ = sender.send(result);
        })
        .map_err(|_| pick_failed())?;
    Ok(receiver)
}

#[cfg(not(windows))]
fn system_dialog(_owner: Option<isize>, _title: String) -> AppResult<PickReceiver> {
    Err(pick_failed())
}

#[derive(Default)]
struct UnpublishedStages(Vec<Uuid>);

impl Drop for UnpublishedStages {
    fn drop(&mut self) {
        if !self.0.is_empty() {
            release_restored(self.0.drain(..));
        }
    }
}

fn import_selected(
    paths: Vec<PathBuf>,
    mut remaining: usize,
    job: &PickJob,
    progress: &PickProgressSender,
) -> AppResult<PickAttachmentsResult> {
    let mut result = PickAttachmentsResult::default();
    let mut unpublished = UnpublishedStages::default();
    for path in paths {
        check_cancelled(&|| job.cancelled())?;
        let filename = path
            .file_name()
            .ok_or_else(pick_failed)?
            .to_string_lossy()
            .into_owned();
        let (file, size) = match open_selected(&path, remaining) {
            Ok(file) => file,
            Err(reason) => {
                result
                    .rejected
                    .push(RejectedAttachment { filename, reason });
                continue;
            }
        };
        let lock = runtime_unlocked()?;
        let staged_id = stages()?.begin(size)?;
        drop(lock);
        unpublished.0.push(staged_id);
        let report = |uploaded| {
            progress
                .send(PickProgress {
                    filename: filename.clone(),
                    size,
                    uploaded,
                })
                .map_err(|_| pick_cancelled())
        };
        report(0)?;
        let mut last_progress = Instant::now();
        let transferred = copy_selected(
            file,
            size,
            || job.cancelled(),
            |offset, chunk| {
                let lock = runtime_unlocked()?;
                stages()?.write(staged_id, offset, chunk)?;
                drop(lock);
                if offset + chunk.len() == size || last_progress.elapsed() >= PROGRESS_INTERVAL {
                    report(offset + chunk.len())?;
                    last_progress = Instant::now();
                }
                Ok(())
            },
        );
        match transferred {
            Ok(()) => {}
            Err(AppError::Validation { code, .. }) if code == "COMPOSE_ATTACHMENT_PICK_READ" => {
                unpublished.0.pop();
                release_restored(std::iter::once(staged_id));
                result.rejected.push(RejectedAttachment {
                    filename,
                    reason: "unreadable",
                });
                continue;
            }
            Err(error) => return Err(error),
        }
        remaining -= size;
        result.attachments.push(PickedAttachment {
            filename,
            size,
            staged_id,
            mime_type: mime_guess::from_path(&path)
                .first_or_octet_stream()
                .essence_str()
                .to_owned(),
        });
    }
    check_cancelled(&|| job.cancelled())?;
    unpublished.0.clear();
    Ok(result)
}

fn open_selected(path: &Path, remaining: usize) -> Result<(File, usize), &'static str> {
    let file = File::open(path).map_err(|_| "unreadable")?;
    let metadata = file.metadata().map_err(|_| "unreadable")?;
    if !metadata.is_file() {
        return Err("unreadable");
    }
    let size = usize::try_from(metadata.len()).map_err(|_| "too_large")?;
    if size > remaining {
        return Err("too_large");
    }
    Ok((file, size))
}

pub(super) fn copy_selected(
    mut source: impl Read,
    size: usize,
    cancelled: impl Fn() -> bool,
    mut write: impl FnMut(usize, &[u8]) -> AppResult<()>,
) -> AppResult<()> {
    let mut buffer = vec![0; MAX_CHUNK_BYTES.min(size)];
    let mut offset = 0;
    while offset < size {
        check_cancelled(&cancelled)?;
        let count = (size - offset).min(buffer.len());
        let chunk = &mut buffer[..count];
        source.read_exact(chunk).map_err(|_| unreadable())?;
        check_cancelled(&cancelled)?;
        write(offset, chunk)?;
        offset += count;
    }
    check_cancelled(&cancelled)?;
    let mut extra = [0; 1];
    if source.read(&mut extra).map_err(|_| unreadable())? != 0 {
        return Err(unreadable());
    }
    Ok(())
}

fn check_cancelled(cancelled: &impl Fn() -> bool) -> AppResult<()> {
    if cancelled() {
        Err(pick_cancelled())
    } else {
        Ok(())
    }
}

fn pick_failed() -> AppError {
    AppError::validation("COMPOSE_ATTACHMENT_PICK_FAILED", "无法选择附件，请重试")
}

fn pick_cancelled() -> AppError {
    AppError::validation("COMPOSE_ATTACHMENT_PICK_CANCELLED", "附件导入已取消")
}

fn unreadable() -> AppError {
    AppError::validation(
        "COMPOSE_ATTACHMENT_PICK_READ",
        "无法读取附件或文件大小已变化",
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selected_files_publish_verified_bytes_and_cancelled_import_releases_capacity() {
        let Some(_paths) = crate::tests::profile::isolated_profile(
            "message::compose_attachment::picker::tests::selected_files_publish_verified_bytes_and_cancelled_import_releases_capacity",
        ) else {
            return;
        };
        let directory = tempfile::tempdir().unwrap();
        let selected = directory.path().join("选中的文件.bin");
        let rejected = directory.path().join("too-large.bin");
        let bytes = vec![123; MAX_CHUNK_BYTES + 13];
        std::fs::write(&selected, &bytes).unwrap();
        std::fs::write(&rejected, b"x").unwrap();
        let job = PickJob::register(Uuid::new_v4()).unwrap().unwrap();
        let (progress, mut updates) = tokio::sync::mpsc::unbounded_channel();
        let result = import_selected(
            vec![selected.clone(), rejected],
            bytes.len(),
            &job,
            &progress,
        )
        .unwrap();
        assert_eq!(result.attachments.len(), 1);
        assert_eq!(result.rejected.len(), 1);
        assert_eq!(result.rejected[0].reason, "too_large");
        let picked = &result.attachments[0];
        assert_eq!(picked.filename, "选中的文件.bin");
        assert_eq!(picked.size, bytes.len());
        assert_eq!(
            stages().unwrap().get(picked.staged_id).unwrap().as_slice(),
            bytes
        );
        assert_eq!(updates.try_recv().unwrap().uploaded, 0);
        assert!(
            std::iter::from_fn(|| updates.try_recv().ok())
                .any(|update| update.uploaded == bytes.len())
        );
        release_restored(std::iter::once(picked.staged_id));
        assert_eq!(stages().unwrap().reserved, 0);
        drop(updates);
        let error = import_selected(vec![selected], bytes.len(), &job, &progress)
            .err()
            .unwrap();
        assert!(
            error
                .to_string()
                .contains("COMPOSE_ATTACHMENT_PICK_CANCELLED")
        );
        assert_eq!(stages().unwrap().reserved, 0);
        assert!(stages().unwrap().entries.is_empty());
    }

    #[test]
    fn native_pick_treats_early_cancel_and_active_cancel_as_cancelled() {
        let mut jobs = PickJobs::default();
        let now = Instant::now();
        let cancelled_before_start = Uuid::new_v4();
        jobs.cancel(cancelled_before_start, now);
        assert!(jobs.start(cancelled_before_start, now).unwrap().is_none());

        let next = Uuid::new_v4();
        let flag = jobs.start(next, now).unwrap().unwrap();
        assert!(jobs.start(Uuid::new_v4(), now).is_err());
        assert!(!flag.load(Ordering::Relaxed));
        jobs.cancel(next, now);
        assert!(flag.load(Ordering::Relaxed));
    }

    #[test]
    fn picker_budget_checks_the_opened_file_before_copying_bytes() {
        let directory = tempfile::tempdir().unwrap();
        let file = directory.path().join("测试.txt");
        std::fs::write(&file, b"payload").unwrap();
        assert_eq!(open_selected(&file, 6).unwrap_err(), "too_large");
        assert_eq!(open_selected(&file, 7).unwrap().1, 7);
        assert_eq!(
            open_selected(directory.path(), 4096).unwrap_err(),
            "unreadable"
        );
    }
}

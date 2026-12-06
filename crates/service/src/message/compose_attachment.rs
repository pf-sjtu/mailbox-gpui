//! 撰写附件的原生二进制 IPC 暂存。完成后只通过不可猜测的标识引用。
use mailbox_core::{AppError, AppResult};
use serde::Deserialize;
use std::{
    collections::HashMap,
    sync::{Arc, Mutex, MutexGuard, OnceLock},
};
use uuid::Uuid;

use crate::dtos::AppCommandErrorDto;
use crate::dtos::AppLockRuntimeState;

pub mod picker;

const MAX_FILE_BYTES: usize = 25 * 1024 * 1024;
const MAX_CHUNK_BYTES: usize = 512 * 1024;
const MAX_RESERVED_BYTES: usize = 100 * 1024 * 1024;
const MAX_STAGES: usize = 1024;

static ATTACHMENTS: OnceLock<Mutex<AttachmentStages>> = OnceLock::new();

struct AttachmentStage {
    size: usize,
    bytes: Arc<Vec<u8>>,
}

impl AttachmentStage {
    fn complete(&self) -> bool {
        self.bytes.len() == self.size
    }
}

#[derive(Default)]
struct AttachmentStages {
    entries: HashMap<Uuid, AttachmentStage>,
    reserved: usize,
}

impl AttachmentStages {
    fn check_capacity(&self, additional: usize, size: usize) -> AppResult<()> {
        if additional > MAX_STAGES - self.entries.len() || size > MAX_RESERVED_BYTES - self.reserved
        {
            return Err(budget_exceeded());
        }
        Ok(())
    }

    fn insert(&mut self, bytes: Vec<u8>, size: usize) -> Uuid {
        let id = Uuid::new_v4();
        self.entries.insert(
            id,
            AttachmentStage {
                size,
                bytes: Arc::new(bytes),
            },
        );
        self.reserved += size;
        id
    }

    fn begin(&mut self, size: usize) -> AppResult<Uuid> {
        if size > MAX_FILE_BYTES {
            return Err(budget_exceeded());
        }
        self.check_capacity(1, size)?;
        let mut bytes = Vec::new();
        bytes
            .try_reserve_exact(size)
            .map_err(|_| budget_exceeded())?;
        Ok(self.insert(bytes, size))
    }

    fn write(&mut self, id: Uuid, offset: usize, chunk: &[u8]) -> AppResult<()> {
        let stage = self.entries.get_mut(&id).ok_or_else(unavailable)?;
        if stage.complete()
            || offset != stage.bytes.len()
            || chunk.is_empty()
            || chunk.len() > MAX_CHUNK_BYTES
            || chunk.len() > stage.size - offset
        {
            return Err(invalid_chunk());
        }
        Arc::get_mut(&mut stage.bytes)
            .ok_or_else(unavailable)?
            .extend_from_slice(chunk);
        Ok(())
    }

    fn get(&self, id: Uuid) -> AppResult<Arc<Vec<u8>>> {
        self.entries
            .get(&id)
            .filter(|stage| stage.complete())
            .map(|stage| Arc::clone(&stage.bytes))
            .ok_or_else(unavailable)
    }

    fn release(&mut self, id: Uuid) {
        if let Some(stage) = self.entries.remove(&id) {
            self.reserved -= stage.size;
        }
    }

    fn cancel_incomplete(&mut self) {
        self.entries.retain(|_, stage| {
            let complete = stage.complete();
            if !complete {
                self.reserved -= stage.size;
            }
            complete
        });
    }

    fn restore(&mut self, contents: Vec<Vec<u8>>) -> AppResult<Vec<Uuid>> {
        let size = contents
            .iter()
            .try_fold(0usize, |sum, bytes| sum.checked_add(bytes.len()))
            .ok_or_else(budget_exceeded)?;
        self.check_capacity(contents.len(), size)?;
        Ok(contents
            .into_iter()
            .map(|bytes| {
                let size = bytes.len();
                self.insert(bytes, size)
            })
            .collect())
    }
}

fn stages() -> AppResult<MutexGuard<'static, AttachmentStages>> {
    ATTACHMENTS
        .get_or_init(Mutex::default)
        .lock()
        .map_err(|_| unavailable())
}

fn budget_exceeded() -> AppError {
    AppError::validation(
        "COMPOSE_ATTACHMENT_BUDGET",
        "附件暂存空间不足，请移除不需要的附件后重试",
    )
}

fn unavailable() -> AppError {
    AppError::validation("COMPOSE_ATTACHMENT_UNAVAILABLE", "附件未完成导入或已移除")
}

fn invalid_chunk() -> AppError {
    AppError::validation(
        "COMPOSE_ATTACHMENT_CHUNK_INVALID",
        "附件数据块无效，请重试导入",
    )
}

fn ensure_unlocked() -> AppResult<()> {
    crate::require_app_unlocked().map_err(|reason| AppError::validation("APP_LOCKED", reason))
}

fn runtime_unlocked() -> AppResult<MutexGuard<'static, AppLockRuntimeState>> {
    let lock = crate::app_lock_state().lock().map_err(|_| unavailable())?;
    if lock.locked {
        return Err(AppError::validation("APP_LOCKED", "请解锁后操作附件"));
    }
    Ok(lock)
}

pub(crate) fn read_completed(id: Uuid) -> AppResult<Vec<u8>> {
    let lock = runtime_unlocked()?;
    let bytes = stages()?.get(id)?;
    drop(lock);
    Ok(bytes.as_ref().clone())
}

pub(super) fn stage_restored(contents: Vec<Vec<u8>>) -> AppResult<Vec<Uuid>> {
    if contents.is_empty() {
        return Ok(Vec::new());
    }
    let lock = runtime_unlocked()?;
    let result = stages()?.restore(contents);
    drop(lock);
    result
}

pub(super) fn release_restored(ids: impl Iterator<Item = Uuid>) {
    if let Ok(mut staged) = stages() {
        for id in ids {
            staged.release(id);
        }
    }
}

pub(crate) fn cancel_incomplete_on_lock() {
    picker::cancel_on_lock();
    if let Some(registry) = ATTACHMENTS.get()
        && let Ok(mut staged) = registry.lock()
    {
        staged.cancel_incomplete();
    }
}

/// 开始撰写附件。
#[derive(Deserialize)]
pub struct BeginComposeAttachment {
    /// 大小。
    pub size: usize,
}

/// 为声明大小的附件分配暂存标识。
///
/// # Errors
///
/// 附件暂存、原生选择器或应用锁检查失败时返回结构化业务错误。
#[allow(clippy::needless_pass_by_value, reason = "保持既有请求参数签名")]
pub fn compose_attachment_begin(
    request: BeginComposeAttachment,
) -> Result<Uuid, AppCommandErrorDto> {
    let result = (|| {
        ensure_unlocked()?;
        let lock = runtime_unlocked()?;
        let result = stages()?.begin(request.size);
        drop(lock);
        result
    })();
    result.map_err(AppCommandErrorDto::from_app_error)
}

/// 按顺序写入附件暂存块。
///
/// # Errors
///
/// 应用锁定、附件句柄失效或分块不符合暂存限制时返回结构化错误。
pub fn compose_attachment_write(
    id: Uuid,
    offset: usize,
    chunk: &[u8],
) -> Result<(), AppCommandErrorDto> {
    write_chunk(id, offset, chunk).map_err(AppCommandErrorDto::from_app_error)
}

fn write_chunk(id: Uuid, offset: usize, chunk: &[u8]) -> AppResult<()> {
    // 开始导入已检查设置。后续数据块复用运行时锁，避免逐块访问磁盘。
    let lock = runtime_unlocked()?;
    let result = stages()?.write(id, offset, chunk);
    drop(lock);
    result
}

/// 释放指定的附件暂存数据。
///
/// # Errors
///
/// 附件暂存、原生选择器或应用锁检查失败时返回结构化业务错误。
pub fn compose_attachment_release(attachment_id: Uuid) -> Result<(), AppCommandErrorDto> {
    stages()
        .map(|mut staged| staged.release(attachment_id))
        .map_err(AppCommandErrorDto::from_app_error)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn appended_chunks_are_immutable_once_complete_and_survive_pending_cancel() {
        let mut stages = AttachmentStages::default();
        let complete = stages.begin(MAX_CHUNK_BYTES + 1).unwrap();
        let pending = stages.begin(10).unwrap();
        let first = vec![0xa7; MAX_CHUNK_BYTES];
        assert!(stages.write(complete, 1, &first).is_err());
        stages.write(complete, 0, &first).unwrap();
        assert!(stages.get(complete).is_err());
        assert!(stages.write(complete, MAX_CHUNK_BYTES, &[4, 5]).is_err());
        stages.write(complete, MAX_CHUNK_BYTES, &[0x29]).unwrap();
        assert!(stages.write(complete, 0, &[0]).is_err());
        stages.cancel_incomplete();
        assert!(stages.write(pending, 0, &[1]).is_err());
        let bytes = stages.get(complete).unwrap();
        assert_eq!(&bytes[..MAX_CHUNK_BYTES], first.as_slice());
        assert_eq!(bytes[MAX_CHUNK_BYTES], 0x29);
        stages.release(complete);
        stages.release(complete);
        assert_eq!(stages.reserved, 0);
        assert!(stages.get(complete).is_err());
    }

    #[test]
    fn body_budget_counts_pending_and_restore_reserves_the_batch_atomically() {
        let mut stages = AttachmentStages::default();
        assert!(stages.begin(MAX_FILE_BYTES + 1).is_err());
        for _ in 0..MAX_RESERVED_BYTES / MAX_FILE_BYTES {
            stages.begin(MAX_FILE_BYTES).unwrap();
        }
        assert!(stages.restore(vec![Vec::new(), vec![1]]).is_err());
        assert_eq!(stages.entries.len(), MAX_RESERVED_BYTES / MAX_FILE_BYTES);
        stages.cancel_incomplete();
        let ids = stages.restore(vec![Vec::new(), vec![0, 1]]).unwrap();
        assert!(stages.get(ids[0]).unwrap().is_empty());
        assert_eq!(stages.get(ids[1]).unwrap().as_slice(), &[0, 1]);
    }
}

#[cfg(test)]
#[path = "compose_attachment/pick_tests.rs"]
mod pick_tests;

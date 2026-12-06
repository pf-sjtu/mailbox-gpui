//! 只逐出可重新下载的完整正文缓存；保留信封、全文索引和 UID。
use mailbox_storage::{BlobStore, BodyCacheCursor, BodyCacheEntry, MailboxStore};
use std::{
    collections::VecDeque,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

#[cfg(test)]
mod tests;

const EVICTION_SCAN_ROWS: u32 = 500;
const EVICTION_MAX_ENTRIES: usize = 100;

#[derive(Default)]
pub(crate) struct BodyCacheEviction {
    after: Option<BodyCacheCursor>,
    pending: VecDeque<BodyCacheEntry>,
}

impl BodyCacheEviction {
    pub(crate) fn has_more(&self) -> bool {
        self.after.is_some() || !self.pending.is_empty()
    }

    fn evict_round(
        &mut self,
        store: &MailboxStore,
        blobs: &BlobStore,
        before: i64,
        quota: u64,
        blocked: impl Fn() -> bool,
    ) -> Result<usize, String> {
        if blocked() {
            return Ok(0);
        }
        let measured_excess = if self.has_more() {
            None
        } else {
            let excess = store
                .body_cache_excess_bytes(quota)
                .map_err(|e| e.to_string())?;
            if excess == 0 {
                return Ok(0);
            }
            Some(excess)
        };
        let cutoff = UNIX_EPOCH + Duration::from_secs(u64::try_from(before).unwrap_or(0));
        if self.pending.is_empty() {
            let page = store
                .scan_body_cache_candidates(EVICTION_SCAN_ROWS, before, self.after)
                .map_err(|e| e.to_string())?;
            self.after = page.next;
            self.pending = page.candidates.into();
        }
        // 保护行占满的续页无需聚合用量。有实际候选时仍按当前数据库配额校验。
        if self.pending.is_empty() {
            return Ok(0);
        }
        let mut excess = if let Some(excess) = measured_excess {
            excess
        } else {
            store
                .body_cache_excess_bytes(quota)
                .map_err(|e| e.to_string())?
        };
        if excess == 0 {
            *self = Self::default();
            return Ok(0);
        }
        let start = Instant::now();
        let mut deleted = 0;
        for _ in 0..EVICTION_MAX_ENTRIES {
            if start.elapsed() >= Duration::from_millis(250) || blocked() {
                break;
            }
            let Some(entry) = self.pending.front() else {
                break;
            };
            let refs = store.evict_body_cache(entry).map_err(|e| e.to_string())?;
            for reference in &refs {
                if blobs
                    .delete_ref_if_old(reference, cutoff)
                    .map_err(|e| e.to_string())?
                {
                    deleted += 1;
                }
            }
            if !refs.is_empty() {
                excess = excess.saturating_sub(entry.bytes);
            }
            self.pending.pop_front();
            if excess == 0 {
                *self = Self::default();
                break;
            }
        }
        Ok(deleted)
    }
}

pub(crate) fn maintain_body_cache(
    store: &MailboxStore,
    blobs: &BlobStore,
    files: &[String],
    quota: u64,
    eviction: &mut BodyCacheEviction,
) -> Result<(usize, usize), String> {
    let start = Instant::now();
    let mut processed = 0;
    for body_ref in files {
        if start.elapsed() > Duration::from_millis(250) || crate::app_lock_blocks_background_work()
        {
            break;
        }
        processed += 1;
        if quota == 0 {
            continue;
        }
        let Ok(meta) = std::fs::metadata(blobs.root().join(body_ref)) else {
            continue;
        };
        let modified = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .and_then(|d| i64::try_from(d.as_secs()).ok())
            .unwrap_or(0);
        store
            .discover_body_cache_file(body_ref, meta.len(), modified)
            .map_err(|e| e.to_string())?;
    }
    if quota == 0 {
        *eviction = BodyCacheEviction::default();
        return Ok((0, processed));
    }
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|e| e.to_string())?
        .as_secs();
    let before = i64::try_from(now.saturating_sub(60)).unwrap_or(i64::MAX);
    let deleted = eviction.evict_round(
        store,
        blobs,
        before,
        quota,
        crate::app_lock_blocks_background_work,
    )?;
    Ok((deleted, processed))
}

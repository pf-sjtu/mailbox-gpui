//! 有界、跨轮续扫的 blob 目录游标。
use std::{
    fs,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

pub(crate) const BLOB_SCAN_COOLDOWN: Duration = Duration::from_hours(6);

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Phase {
    #[default]
    Idle,
    BlobScan,
    Cooldown {
        until: Instant,
    },
}

#[derive(Default)]
pub(crate) struct BlobScan {
    root: PathBuf,
    phase: Phase,
    stack: Vec<fs::ReadDir>,
    pending: std::collections::VecDeque<String>,
}

impl BlobScan {
    pub(crate) fn defer(&mut self, files: &[String]) {
        if !files.is_empty() {
            self.pending.extend(files.iter().cloned());
            self.phase = Phase::BlobScan;
        }
    }

    pub(crate) fn cooldown_remaining(&self, now: Instant) -> Option<Duration> {
        if !self.pending.is_empty() {
            return None;
        }
        match self.phase {
            Phase::Cooldown { until } if now < until => Some(until.saturating_duration_since(now)),
            _ => None,
        }
    }

    #[allow(dead_code)]
    pub(crate) fn phase(&self) -> Phase {
        self.phase
    }

    pub(crate) fn next(
        &mut self,
        root: &Path,
        entries: usize,
        time: Duration,
    ) -> Result<Vec<String>, String> {
        self.next_at(root, entries, time, Instant::now())
    }

    pub(crate) fn next_at(
        &mut self,
        root: &Path,
        entries: usize,
        time: Duration,
        now: Instant,
    ) -> Result<Vec<String>, String> {
        let root_changed = self.root != root;
        if root_changed {
            self.root = root.to_path_buf();
            self.stack.clear();
            self.pending.clear();
            self.phase = Phase::Idle;
        }
        match self.phase {
            Phase::Cooldown { until } if now < until => return Ok(Vec::new()),
            Phase::Idle | Phase::Cooldown { .. } => {
                self.phase = Phase::BlobScan;
                match fs::read_dir(root) {
                    Ok(dir) => self.stack.push(dir),
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                        self.phase = Phase::Cooldown {
                            until: now + BLOB_SCAN_COOLDOWN,
                        };
                        return Ok(Vec::new());
                    }
                    Err(e) => return Err(e.to_string()),
                }
            }
            Phase::BlobScan => {}
        }
        let start = Instant::now();
        let mut scanned = 0;
        let mut out = Vec::new();
        while scanned < entries && start.elapsed() < time {
            if let Some(file) = self.pending.pop_front() {
                out.push(file);
                scanned += 1;
                continue;
            }
            let Some(dir) = self.stack.last_mut() else {
                break;
            };
            let Some(entry) = dir.next() else {
                self.stack.pop();
                continue;
            };
            scanned += 1;
            let entry = entry.map_err(|e| e.to_string())?;
            let kind = entry.file_type().map_err(|e| e.to_string())?;
            // 不跟随 symlink/junction；避免扫描越界及循环。
            if kind.is_symlink() {
                continue;
            }
            if kind.is_dir() {
                match fs::read_dir(entry.path()) {
                    Ok(child) => self.stack.push(child),
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                    Err(e) => return Err(e.to_string()),
                }
            } else if kind.is_file() {
                let rel = entry
                    .path()
                    .strip_prefix(root)
                    .map_err(|e| e.to_string())?
                    .to_string_lossy()
                    .replace('\\', "/");
                out.push(rel);
            }
        }
        if self.stack.is_empty() && self.pending.is_empty() {
            self.phase = Phase::Cooldown {
                until: now + BLOB_SCAN_COOLDOWN,
            };
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bounded_rounds_resume_and_cover_later_files() {
        let dir = tempfile::tempdir().unwrap();
        for i in 0..13 {
            fs::write(dir.path().join(format!("{i}")), b"x").unwrap();
        }
        let mut scan = BlobScan::default();
        let mut found = std::collections::HashSet::new();
        for _ in 0..7 {
            let page = scan.next(dir.path(), 2, Duration::from_secs(1)).unwrap();
            assert!(page.len() <= 2);
            found.extend(page);
        }
        assert_eq!(found.len(), 13);
    }

    #[test]
    fn deferred_tail_is_processed_before_advancing_directory() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("one"), b"x").unwrap();
        fs::write(dir.path().join("two"), b"x").unwrap();
        let mut scan = BlobScan::default();
        let first = scan.next(dir.path(), 1, Duration::from_secs(1)).unwrap();
        scan.defer(&first);
        assert_eq!(
            scan.next(dir.path(), 1, Duration::from_secs(1)).unwrap(),
            first
        );
        let second = scan.next(dir.path(), 1, Duration::from_secs(1)).unwrap();
        assert_ne!(second, first);
    }

    #[test]
    fn enters_six_hour_cooldown_after_full_blob_scan_pass() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("only"), b"x").unwrap();
        let mut scan = BlobScan::default();
        let t0 = Instant::now();
        let batch = scan
            .next_at(dir.path(), 10, Duration::from_secs(1), t0)
            .unwrap();
        assert_eq!(batch.len(), 1);
        assert!(matches!(scan.phase(), Phase::Cooldown { .. }));
        assert_eq!(scan.cooldown_remaining(t0), Some(BLOB_SCAN_COOLDOWN));

        // 冷却期内不再重复遍历目录
        let t1 = t0 + Duration::from_hours(1);
        assert!(
            scan.next_at(dir.path(), 10, Duration::from_secs(1), t1)
                .unwrap()
                .is_empty()
        );

        // 超过 6 小时冷却后重新开始一轮扫描
        let t2 = t0 + BLOB_SCAN_COOLDOWN;
        let rescan = scan
            .next_at(dir.path(), 10, Duration::from_secs(1), t2)
            .unwrap();
        assert_eq!(rescan.len(), 1);
    }
}

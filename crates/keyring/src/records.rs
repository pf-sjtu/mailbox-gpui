use crate::{Error, MAX_UTF16_UNITS, split_secret};

const CHUNK_PREFIX: &str = "mailbox-chunked:";
const MAX_CHUNKS: usize = 64;

pub(crate) trait RawCredentials {
    fn read(&self, name: &str) -> Result<Option<String>, Error>;
    fn write(&self, name: &str, value: &str) -> Result<(), Error>;
    fn remove(&self, name: &str) -> Result<bool, Error>;
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Slot {
    Legacy,
    A,
    B,
}

impl Slot {
    fn chunk_name(self, base: &str, index: usize) -> String {
        let prefix = match self {
            Self::Legacy => "",
            Self::A => "a/",
            Self::B => "b/",
        };
        format!("{base}/{prefix}c{index}")
    }
}

#[derive(Clone, Copy)]
struct Manifest {
    slot: Slot,
    count: usize,
}

fn manifest(value: &str) -> Result<Option<Manifest>, Error> {
    let Some(meta) = value.strip_prefix(CHUNK_PREFIX) else {
        return Ok(None);
    };
    // v1 只把正整数标记当作分片。旧版允许其余前缀字面量作为直接凭据。
    if let Some(count) = meta.strip_prefix("v1:") {
        let Ok(count) = count.parse::<usize>() else {
            return Ok(None);
        };
        return match count {
            0 => Ok(None),
            1..=MAX_CHUNKS => Ok(Some(Manifest {
                slot: Slot::Legacy,
                count,
            })),
            _ => Err(Error::InvalidChunks),
        };
    }
    if !meta.starts_with("v2:") {
        return Ok(None);
    }
    let (slot, count) = match meta.rsplit_once(':') {
        Some(("v2:a", count)) => (Slot::A, count),
        Some(("v2:b", count)) => (Slot::B, count),
        _ => return Err(Error::InvalidChunks),
    };
    let count = parse_count(count)
        .filter(|count| *count != 0)
        .ok_or(Error::InvalidChunks)?;
    Ok(Some(Manifest { slot, count }))
}

fn parse_count(value: &str) -> Option<usize> {
    if value.is_empty() || !value.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    value.parse().ok().filter(|count| *count <= MAX_CHUNKS)
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
struct ChunkCounts([usize; 3]);

impl ChunkCounts {
    fn parse(value: Option<&str>) -> Result<Self, Error> {
        let Some(value) = value else {
            return Ok(Self::default());
        };
        let mut fields = value.split(':');
        let mut counts = [0; 3];
        for count in &mut counts {
            *count = fields
                .next()
                .and_then(parse_count)
                .ok_or(Error::InvalidChunks)?;
        }
        if fields.next().is_some() {
            return Err(Error::InvalidChunks);
        }
        Ok(Self(counts))
    }

    fn track(&mut self, manifest: Option<Manifest>) {
        if let Some(Manifest { slot, count }) = manifest {
            let maximum = &mut self.0[slot as usize];
            *maximum = (*maximum).max(count);
        }
    }

    fn write(self, store: &impl RawCredentials, index: &str) -> Result<(), Error> {
        let [legacy, a, b] = self.0;
        store.write(index, &format!("{legacy}:{a}:{b}"))
    }

    fn clean(
        self,
        store: &impl RawCredentials,
        base: &str,
        index: &str,
        active: Option<Manifest>,
    ) -> Result<bool, Error> {
        let mut kept = Self::default();
        kept.track(active);
        let mut removed = false;
        for slot in [Slot::Legacy, Slot::A, Slot::B] {
            let bank = slot as usize;
            for chunk in kept.0[bank]..self.0[bank] {
                removed |= store.remove(&slot.chunk_name(base, chunk))?;
            }
        }
        if kept == Self::default() {
            removed |= store.remove(index)?;
        } else if kept != self {
            kept.write(store, index)?;
        }
        Ok(removed)
    }
}

pub(crate) fn read(store: &impl RawCredentials, base: &str) -> Result<Option<String>, Error> {
    let Some(root) = store.read(base)? else {
        return Ok(None);
    };
    let Some(Manifest { slot, count }) = manifest(&root)? else {
        return Ok(Some(root));
    };
    let mut value = String::new();
    for index in 0..count {
        let part = store
            .read(&slot.chunk_name(base, index))?
            .ok_or(Error::MissingChunk { index, count })?;
        value.push_str(&part);
    }
    Ok(Some(value))
}

pub(crate) fn replace(store: &impl RawCredentials, base: &str, value: &str) -> Result<(), Error> {
    let old = match store.read(base)? {
        Some(root) => manifest(&root)?,
        None => None,
    };
    let index = format!("{base}/chunks");
    let indexed = ChunkCounts::parse(store.read(&index)?.as_deref())?;
    let mut tracked = indexed;
    tracked.track(old);
    let parts = (value.encode_utf16().count() > MAX_UTF16_UNITS || value.starts_with(CHUNK_PREFIX))
        .then(|| split_secret(value, MAX_UTF16_UNITS));
    let next = if let Some(parts) = &parts {
        if parts.len() > MAX_CHUNKS {
            return Err(Error::InvalidChunks);
        }
        let slot = if old.is_some_and(|active| active.slot == Slot::A) {
            Slot::B
        } else {
            Slot::A
        };
        Some(Manifest {
            slot,
            count: parts.len(),
        })
    } else {
        None
    };
    tracked.track(next);
    // 在触碰非活跃分片前登记最大范围。崩溃或写入失败可从该索引继续清理。
    if tracked != indexed {
        tracked.write(store, &index)?;
    }
    if let (Some(parts), Some(Manifest { slot, count })) = (parts, next) {
        for (chunk, part) in parts.iter().enumerate() {
            store.write(&slot.chunk_name(base, chunk), part)?;
        }
        let label = if slot == Slot::A { 'a' } else { 'b' };
        store.write(base, &format!("{CHUNK_PREFIX}v2:{label}:{count}"))?;
    } else {
        // 原生覆盖主条目是提交点，失败仍可读到之前的短值或分块指针。
        store.write(base, value)?;
    }
    if tracked != ChunkCounts::default() {
        // 这里主条目已提交。回收失败时保留索引，在以后写入或显式删除时重试。
        let _ = tracked.clean(store, base, &index, next);
    }
    Ok(())
}

pub(crate) fn delete(store: &impl RawCredentials, base: &str) -> Result<bool, Error> {
    let index = format!("{base}/chunks");
    let mut counts =
        ChunkCounts::parse(store.read(&index)?.as_deref()).unwrap_or(ChunkCounts([MAX_CHUNKS; 3]));
    if let Some(root) = store.read(base)? {
        match manifest(&root) {
            Ok(active) => counts.track(active),
            Err(_) => counts = ChunkCounts([MAX_CHUNKS; 3]),
        }
    }
    if counts.0[1..].iter().any(|count| *count > 0) {
        // 主条目删除后仍要保留可能存活的 v2 分片范围。
        counts.write(store, &index)?;
    }
    counts.0[0] = MAX_CHUNKS; // 旧写入中断产生的 v1 孤立分片可能未登记。
    let removed = store.remove(base)?;
    Ok(counts.clean(store, base, &index, None)? || removed)
}

#[cfg(test)]
mod tests;

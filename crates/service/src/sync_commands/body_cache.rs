//! 有界保存已渲染的本地完整正文，并合并同一正文版本上的并发解析。
use super::{BlobStore, MailAttachmentDto, MessageBodyDto, body::cached_body_dto};
use mailbox_core::EmailAddress;
use sha2::{Digest, Sha256};
use std::{
    collections::{HashMap, VecDeque, hash_map::Entry},
    path::PathBuf,
    sync::{Arc, LazyLock, Mutex, MutexGuard, OnceLock, PoisonError},
    time::SystemTime,
};
use uuid::Uuid;

const MAX_ENTRIES: usize = 48;
const MAX_BYTES: usize = 8 * 1024 * 1024;
const RETIRED_READ: &str = "MESSAGE_BODY_REQUEST_CANCELED: app lock state changed";

static CACHE: LazyLock<RenderedBodyCache> = LazyLock::new(RenderedBodyCache::new);

#[derive(Clone, Hash, PartialEq, Eq)]
enum Generation {
    // 引用由存储层一次发布，文件标记用来发现缺失或重新写入。
    Versioned { bytes: u64, modified: SystemTime },
    Content([u8; 32]),
}

#[derive(Clone, Hash, PartialEq, Eq)]
pub(super) struct BodyContentKey {
    root: PathBuf,
    message_id: Uuid,
    reference: String,
    generation: Generation,
}

impl BodyContentKey {
    pub(super) fn from_bytes(
        root: PathBuf,
        message_id: Uuid,
        reference: &str,
        bytes: &[u8],
    ) -> Self {
        Self {
            root,
            message_id,
            reference: reference.to_owned(),
            generation: Generation::Content(Sha256::digest(bytes).into()),
        }
    }
}

pub(super) struct RenderedBody {
    pub(super) body: MessageBodyDto,
    pub(super) raw_bytes: u64,
    pub(super) last_access_record: tokio::sync::Mutex<Option<i64>>,
}

struct CacheEntry {
    key: BodyContentKey,
    value: Arc<RenderedBody>,
    weight: usize,
}

type InFlight = Arc<OnceLock<Option<Arc<RenderedBody>>>>;

#[derive(Default)]
struct CacheState {
    epoch: u64,
    entries: VecDeque<CacheEntry>,
    bytes: usize,
    in_flight: HashMap<BodyContentKey, InFlight>,
}

impl CacheState {
    fn require_epoch(&self, expected: u64) -> Result<(), String> {
        if self.epoch == expected {
            Ok(())
        } else {
            Err(RETIRED_READ.to_owned())
        }
    }

    fn get(&mut self, key: &BodyContentKey) -> Option<Arc<RenderedBody>> {
        let position = self.entries.iter().position(|entry| &entry.key == key)?;
        let entry = self.entries.remove(position)?;
        let value = Arc::clone(&entry.value);
        self.entries.push_back(entry);
        Some(value)
    }

    fn retain_body(&mut self, key: BodyContentKey, value: Arc<RenderedBody>) {
        let weight = retained_bytes(&value.body)
            + size_of::<CacheEntry>()
            + key.root.as_os_str().len()
            + key.reference.capacity();
        if weight > MAX_BYTES {
            return;
        }
        while self.entries.len() >= MAX_ENTRIES || self.bytes + weight > MAX_BYTES {
            if let Some(removed) = self.entries.pop_front() {
                self.bytes -= removed.weight;
            }
        }
        self.bytes += weight;
        self.entries.push_back(CacheEntry { key, value, weight });
    }
}

pub(super) struct RenderedBodyCache(Mutex<CacheState>);

impl RenderedBodyCache {
    pub(super) fn new() -> Self {
        Self(Mutex::new(CacheState::default()))
    }

    fn state(&self) -> MutexGuard<'_, CacheState> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(super) fn epoch(&self) -> u64 {
        self.state().epoch
    }

    pub(super) fn clear(&self) {
        let mut state = self.state();
        *state = CacheState {
            epoch: state.epoch.wrapping_add(1),
            ..CacheState::default()
        };
    }

    pub(super) fn resolve(
        &self,
        epoch: u64,
        key: &BodyContentKey,
        load: impl FnOnce() -> Option<(MessageBodyDto, u64, bool)>,
    ) -> Result<Option<Arc<RenderedBody>>, String> {
        let pending = {
            let mut state = self.state();
            state.require_epoch(epoch)?;
            if let Some(body) = state.get(key) {
                return Ok(Some(body));
            }
            match state.in_flight.entry(key.clone()) {
                Entry::Occupied(flight) => Arc::clone(flight.get()),
                Entry::Vacant(slot) => Arc::clone(slot.insert(Arc::new(OnceLock::new()))),
            }
        };
        // 等待者自己的取消不会取消负责读取与解析的任务。
        let body = pending
            .get_or_init(|| {
                let (body, raw_bytes, cacheable) = load()?;
                let rendered = Arc::new(RenderedBody {
                    body,
                    raw_bytes,
                    last_access_record: tokio::sync::Mutex::new(None),
                });
                let mut state = self.state();
                if cacheable && state.epoch == epoch {
                    state.retain_body(key.clone(), Arc::clone(&rendered));
                }
                Some(rendered)
            })
            .clone();
        let mut state = self.state();
        state.require_epoch(epoch)?;
        if state
            .in_flight
            .get(key)
            .is_some_and(|flight| Arc::ptr_eq(flight, &pending))
        {
            state.in_flight.remove(key);
        }
        Ok(body)
    }
}

fn addresses_bytes(addresses: &Vec<EmailAddress>) -> usize {
    addresses.capacity() * size_of::<EmailAddress>()
        + addresses
            .iter()
            .map(|address| {
                address.address.capacity()
                    + address.display_name.as_ref().map_or(0, String::capacity)
            })
            .sum::<usize>()
}

fn retained_bytes(body: &MessageBodyDto) -> usize {
    size_of::<RenderedBody>()
        + body.message_id.capacity()
        + body.text.capacity()
        + body.html.as_ref().map_or(0, String::capacity)
        + body.attachments.capacity() * size_of::<MailAttachmentDto>()
        + body
            .attachments
            .iter()
            .map(|attachment| {
                attachment.filename.capacity()
                    + attachment.mime_type.capacity()
                    + attachment.content_id.as_ref().map_or(0, String::capacity)
                    + attachment.content_base64.capacity()
            })
            .sum::<usize>()
        + body.reply_headers.as_ref().map_or(0, |headers| {
            addresses_bytes(&headers.to)
                + addresses_bytes(&headers.cc)
                + addresses_bytes(&headers.reply_to)
        })
}

pub(crate) fn clear_native_body_cache() {
    CACHE.clear();
}

pub(super) fn current_epoch() -> u64 {
    CACHE.epoch()
}

pub(super) fn ensure_current(epoch: u64) -> Result<(), String> {
    crate::require_app_unlocked()?;
    ensure_epoch(epoch)
}

pub(super) fn ensure_epoch(epoch: u64) -> Result<(), String> {
    CACHE.state().require_epoch(epoch)
}

/// 调用方已持有当前正文引用的 GC 保护。
pub(super) fn read_cached_render(
    blobs: &BlobStore,
    message_id: Uuid,
    reference: &str,
    epoch: u64,
) -> Result<Option<Arc<RenderedBody>>, String> {
    if let Ok(Some(stamp)) = blobs.versioned_plain_body_stamp(reference) {
        let key = BodyContentKey {
            root: blobs.root(),
            message_id,
            reference: reference.to_owned(),
            generation: Generation::Versioned {
                bytes: stamp.0,
                modified: stamp.1,
            },
        };
        return CACHE.resolve(epoch, &key, || {
            let bytes = blobs.read(reference).ok()?;
            let stable = blobs
                .versioned_plain_body_stamp(reference)
                .is_ok_and(|after| after == Some(stamp));
            Some((
                cached_body_dto(message_id, &bytes),
                bytes.len() as u64,
                stable,
            ))
        });
    }

    let Ok(bytes) = blobs.read(reference) else {
        return Ok(None);
    };
    // 历史固定引用可能被替换，密文也须先成功认证。等长度替换不能误命中。
    let key = BodyContentKey::from_bytes(blobs.root(), message_id, reference, &bytes);
    CACHE.resolve(epoch, &key, || {
        Some((
            cached_body_dto(message_id, &bytes),
            bytes.len() as u64,
            true,
        ))
    })
}

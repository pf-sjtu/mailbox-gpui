#![allow(clippy::wildcard_imports)]
use super::*;
use sha2::{Digest, Sha256};
use std::sync::atomic::{AtomicU64, Ordering};

pub(super) static ARCHIVE_LOOKUPS: AtomicU64 = AtomicU64::new(0);
pub(super) static ARCHIVE_HASH_HITS: AtomicU64 = AtomicU64::new(0);
pub(super) static ARCHIVE_REUSED: AtomicU64 = AtomicU64::new(0);

/// 命中档案时反查实体后的渲染单元。
pub(super) struct ArchivedSpan {
    pub(super) start: usize,
    pub(super) end: usize,
    pub(super) kind: String,
    pub(super) split: u32,
    pub(super) normalized: String,
    pub(super) ordinal: u32,
    pub(super) original: String,
}

/// 待落库/渲染的 detect 实体（normalize 提前算好，DB 闭包内只做 upsert）。
pub(super) struct SpanInput {
    pub(super) start: u32,
    pub(super) end: u32,
    pub(super) kind: String,
    pub(super) normalized: String,
    pub(super) original: String,
    pub(super) split: u32,
}

/// detect 响应里落档案用的版本对。
pub(super) struct DetectVersions {
    pub(super) policy_version: String,
    pub(super) model_version: String,
}

/// system prompt 追加文案：告知模型 `[[KIND_n]]` 语义。
pub(super) const DEID_PLACEHOLDER_HINT: &str = "\n文本中的 [[KIND_n]] 为脱敏占位符，请原样保留（含前后保留的域名/主机部分），\
同号即同一实体；不要还原、猜测或改写其原值。";

/// `npu_active=false` / `degraded=true` 且未允许降级 → `DEID_DEGRADED_REJECTED`。
pub(super) fn reject_degraded(
    npu_active: Option<bool>,
    degraded: Option<bool>,
    allow_degraded: bool,
) -> AppResult<()> {
    if allow_degraded {
        return Ok(());
    }
    if npu_active == Some(false) || degraded == Some(true) {
        return Err(AppError::deid_degraded_rejected(
            "deid service is degraded (npu_active=false); set allow_degraded to bypass",
        ));
    }
    Ok(())
}

/// 检测响应 span 的防御性校验：非空、不越界、按 start 排序后不重叠。
/// 违反契约 → `DEID_PROTOCOL_MISMATCH`（fail-closed，不静默丢弃）。
pub(super) fn validate_entity_spans(text: &str, entities: &[deid::DeidEntity]) -> AppResult<()> {
    let char_count = text.chars().count();
    let mut order: Vec<&deid::DeidEntity> = entities.iter().collect();
    order.sort_by_key(|entity| entity.start);
    let mut last_end = 0u32;
    for entity in order {
        if entity.start >= entity.end || entity.end as usize > char_count || entity.start < last_end
        {
            return Err(AppError::deid_protocol_mismatch(format!(
                "deid detect returned invalid span {}..{} (text chars={char_count})",
                entity.start, entity.end
            )));
        }
        last_end = entity.end;
    }
    Ok(())
}

/// 读取 `(message_id, input_hash)` 档案并反查实体行。
/// 返回 `None` = 未命中 / `policy_version` 不兼容 / 实体行缺失（调用方回退 detect）。
pub(super) fn load_archive(
    store: &MailboxStore,
    message_id: &str,
    input_hash: &str,
    expected_policy: &str,
) -> AppResult<Option<Vec<ArchivedSpan>>> {
    ARCHIVE_LOOKUPS.fetch_add(1, Ordering::SeqCst);
    let Some(record) = store.message_deid_get(message_id, input_hash)? else {
        return Ok(None);
    };
    ARCHIVE_HASH_HITS.fetch_add(1, Ordering::SeqCst);
    if record.policy_version != expected_policy {
        return Ok(None);
    }
    let mut spans = Vec::with_capacity(record.spans.len());
    for span in record.spans {
        let Some(entity) = store.deid_entity_by_id(i64::from(span.entity_id))? else {
            return Ok(None);
        };
        spans.push(ArchivedSpan {
            start: span.start as usize,
            end: span.end as usize,
            kind: entity.kind,
            split: span.split,
            normalized: entity.normalized,
            ordinal: entity.ordinal,
            original: entity.original,
        });
    }
    Ok(Some(spans))
}

/// 档案命中路径的渲染：`normalized` 来自实体字典，与 `apply_spans` 内部对当前文本
/// 计算的归一化键相等（同一输入文本哈希保证逐字相同）。`dropped>0` 说明档案损坏，
/// 返回 `None` 让调用方回退 detect 重写档案。
pub(super) fn render_archived(
    session: &mut DeidSession,
    text: &str,
    archived: &[ArchivedSpan],
) -> Option<String> {
    let mut ordinals: HashMap<(String, String), u32> = HashMap::with_capacity(archived.len());
    for span in archived {
        ordinals.insert((span.kind.clone(), span.normalized.clone()), span.ordinal);
        session
            .originals
            .insert((span.kind.clone(), span.ordinal), span.original.clone());
    }
    let spans: Vec<deid::DeidSpan> = archived
        .iter()
        .map(|span| deid::DeidSpan {
            start: span.start,
            end: span.end,
            kind: span.kind.clone(),
            split: span.split,
        })
        .collect();
    let outcome = deid::apply_spans(text, &spans, |kind, normalized, _original| {
        ordinals
            .get(&(kind.to_owned(), normalized.to_owned()))
            .copied()
            .unwrap_or(0)
    });
    if outcome.dropped > 0 {
        return None;
    }
    for (kind, ordinal) in outcome.used {
        session.allowed.insert((kind, ordinal));
    }
    ARCHIVE_REUSED.fetch_add(1, Ordering::SeqCst);
    Some(outcome.redacted)
}

/// 输入哈希 = 对送给 detect 的最终文本做 sha256 hex。
pub(super) fn sha256_hex(text: &str) -> String {
    let digest = Sha256::digest(text.as_bytes());
    let mut out = String::with_capacity(64);
    for byte in digest {
        let _ = std::fmt::Write::write_fmt(&mut out, format_args!("{byte:02x}"));
    }
    out
}

/// 给 `AppError` 追加上下文后缀（保持变体与 code，只装饰 message）。
pub(super) fn enrich_app_error(error: AppError, extra: &str) -> AppError {
    let decorate = |message: String| format!("{message}；{extra}");
    match error {
        AppError::Network {
            code,
            message,
            retryable,
        } => AppError::Network {
            code,
            message: decorate(message),
            retryable,
        },
        AppError::Auth {
            code,
            message,
            retryable,
        } => AppError::Auth {
            code,
            message: decorate(message),
            retryable,
        },
        AppError::Storage {
            code,
            message,
            retryable,
        } => AppError::Storage {
            code,
            message: decorate(message),
            retryable,
        },
        AppError::Internal {
            code,
            message,
            retryable,
        } => AppError::Internal {
            code,
            message: decorate(message),
            retryable,
        },
        AppError::Validation { code, message } => AppError::Validation {
            code,
            message: decorate(message),
        },
        AppError::NotFound { code, message } => AppError::NotFound {
            code,
            message: decorate(message),
        },
    }
}

//! `DeidSession` 网关单测：本地假 deid HTTP 服务（axum）覆盖
//! 「未命中→detect→落档案」「二次命中不调服务」「不可达/降级 fail-closed」
//! 「Adhoc 不落档案」「restore 只还原本次用过的占位符」。

use super::*;
use crate::tests::{RecordingSecretStore, account_for_test, folder_for_test, message_for_test};
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde_json::{Value, json};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

#[tokio::test]
async fn config_probe_checks_loopback_and_keeps_sample_out_of_archive() {
    let Some(paths) = crate::tests::profile::isolated_profile(
        "ai::deid::tests::config_probe_checks_loopback_and_keeps_sample_out_of_archive",
    ) else {
        return;
    };
    let (base_url, fixture) = start_fake(FakeDeid {
        npu_active: true,
        npu_after: 0,
        health_calls: AtomicUsize::new(0),
        detect_calls: AtomicUsize::new(0),
        detect_failures: 0,
        needles: Vec::new(),
        raw_entities: Some(Vec::new()),
    })
    .await;
    let make_request = |enabled, timeout_secs, clear_token| {
        serde_json::from_value::<DeidConfigSetRequestDto>(json!({
            "enabled": enabled, "base_url": format!(" {base_url} "), "timeout_secs": timeout_secs,
            "categories": [" email ", " "], "min_score": " 0.8 ", "clear_token": clear_token
        }))
        .unwrap()
    };
    let bad = deid_config_set(make_request(true, 0, false))
        .await
        .unwrap_err();
    assert_eq!(bad.code, "DEID_TIMEOUT_INVALID");
    assert_eq!(fixture.health_calls.load(Ordering::SeqCst), 0);
    let token = "synthetic-deid-command-token";
    assert!(
        deid_token_set(DeidTokenSetRequestDto {
            token: format!(" {token} ")
        })
        .unwrap()
        .has_token
    );
    let configured = deid_config_set(make_request(true, 2, false)).await.unwrap();
    assert!(configured.enabled && configured.has_token);
    assert_eq!(configured.base_url, base_url);
    assert_eq!(configured.categories, ["EMAIL"]);
    assert_eq!(configured.reachable, Some(true));
    let before = deid_archive_stats_get().await.unwrap().stored;
    assert_eq!(fixture.detect_calls.load(Ordering::SeqCst), 0);
    let tested = deid_config_test(None).await.unwrap();
    assert!(tested.ok && tested.reachable && !tested.warming_up);
    assert_eq!(tested.policy_version.as_deref(), Some("p1"));
    assert_eq!(fixture.detect_calls.load(Ordering::SeqCst), 1);
    let after = deid_archive_stats_get().await.unwrap().stored;
    assert_eq!(
        (after.archive_count, after.entity_count),
        (before.archive_count, before.entity_count)
    );
    assert!(
        !std::fs::read_to_string(paths.settings_file())
            .unwrap()
            .contains(token)
    );
    assert!(!deid_token_clear().unwrap().has_token);
    let off = deid_config_set(make_request(false, 2, true)).await.unwrap();
    assert!(!off.enabled && !off.has_token);
    assert_eq!(off.reachable, None);
}
/// 假 deid 服务状态：`needles` 在请求 text 里按字符偏移全量命中；
/// `raw_entities` 非空时原样返回（用于构造重叠 span 等违约响应）。
/// `npu_after`：health 被调用满该次数后 `npu_active` 翻转为 true，模拟预热完成。
/// `detect_failures`：前 N 次 detect 返回 503，模拟服务崩溃/瞬断。
struct FakeDeid {
    npu_active: bool,
    npu_after: usize,
    health_calls: AtomicUsize,
    detect_calls: AtomicUsize,
    detect_failures: usize,
    needles: Vec<(String, String)>,
    raw_entities: Option<Vec<Value>>,
}

async fn fake_health(State(state): State<Arc<FakeDeid>>) -> Json<Value> {
    let calls = state.health_calls.fetch_add(1, Ordering::SeqCst) + 1;
    let npu_active = state.npu_active || calls > state.npu_after;
    Json(json!({
        "status": if npu_active { "ok" } else { "degraded" },
        "protocol_version": "1.0",
        "model_version": "fake-model-1",
        "policy_version": "p1",
        "npu_active": npu_active,
        "degraded": !npu_active,
        "rules_version": "r1"
    }))
}

async fn fake_detect(State(state): State<Arc<FakeDeid>>, body: String) -> Response {
    let call = state.detect_calls.fetch_add(1, Ordering::SeqCst) + 1;
    if call <= state.detect_failures {
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(json!({"code": "DEID_INTERNAL"})),
        )
            .into_response();
    }
    let entities = if let Some(raw) = &state.raw_entities {
        raw.clone()
    } else {
        let text = serde_json::from_str::<Value>(&body)
            .ok()
            .and_then(|v| v.get("text").and_then(Value::as_str).map(str::to_owned))
            .unwrap_or_default();
        let mut found = Vec::new();
        for (needle, kind) in &state.needles {
            let mut from = 0usize;
            while let Some(pos) = text[from..].find(needle.as_str()) {
                let byte_start = from + pos;
                let byte_end = byte_start + needle.len();
                // 服务端契约：start/end 是 Unicode 字符偏移。
                let start = text[..byte_start].chars().count();
                let end = start + needle.chars().count();
                // 服务端契约：local_end/host_end 是全文绝对字符偏移（非 span 相对）。
                let rel = |byte_idx: usize| needle[..byte_idx].chars().count();
                let local_end = (kind == "EMAIL").then(|| start + needle.find('@').map_or(0, rel));
                let host_end = (kind == "URL").then(|| {
                    let rel_end = needle
                        .find("://")
                        .and_then(|scheme| {
                            needle[scheme + 3..].find('/').map(|tail| scheme + 3 + tail)
                        })
                        .unwrap_or(needle.len());
                    start + rel(rel_end)
                });
                let mut entity = json!({
                    "start": start,
                    "end": end,
                    "kind": kind,
                    "text": needle,
                    "score": 1.0,
                    "detector": "rule"
                });
                if let Some(local_end) = local_end {
                    entity["local_end"] = json!(local_end);
                }
                if let Some(host_end) = host_end {
                    entity["host_end"] = json!(host_end);
                }
                found.push(entity);
                from = byte_end;
            }
        }
        found.sort_by_key(|entity| entity["start"].as_u64().unwrap_or(0));
        found
    };
    Json(json!({
        "entities": entities,
        "protocol_version": "1.0",
        "model_version": "fake-model-1",
        "policy_version": "p1",
        "npu_active": state.npu_active
    }))
    .into_response()
}

/// 起本地假 deid 服务，返回 `(base_url, 状态)`（状态用于断言 detect 次数）。
async fn start_fake(state: FakeDeid) -> (String, Arc<FakeDeid>) {
    let state = Arc::new(state);
    let router = Router::new()
        .route("/v1/health", get(fake_health))
        .route("/v1/detect", post(fake_detect))
        .with_state(state.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("fake deid binds");
    let port = listener.local_addr().expect("local addr").port();
    tokio::spawn(async move {
        let _ = axum::serve(listener, router).await;
    });
    (format!("http://127.0.0.1:{port}"), state)
}

fn temp_db() -> (tempfile::TempDir, DbService) {
    let dir = tempfile::tempdir().expect("tempdir");
    let paths = AppPaths::from_config_dir(dir.path());
    let db = DbService::open_app(&paths).expect("db service opens");
    (dir, db)
}

async fn insert_message(db: &DbService) -> Uuid {
    let account = account_for_test("user@example.com");
    let folder = folder_for_test(account.id, "Inbox", SpecialUse::Inbox);
    let message = message_for_test(account.id, folder.id, "脱敏测试");
    let message_id = message.id;
    db.write(move |store| {
        store.insert_account(&account)?;
        store.insert_folder(&folder)?;
        store.insert_message_envelope(&message)?;
        Ok(())
    })
    .await
    .expect("message inserts");
    message_id
}

fn enabled_config(base_url: String, allow_degraded: bool) -> AppConfig {
    let mut config = AppConfig::default();
    config.deid.enabled = true;
    config.deid.base_url = base_url;
    config.deid.timeout_secs = 2;
    config.deid.allow_degraded = allow_degraded;
    config
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn disabled_session_passes_text_through() {
    let (_dir, db) = temp_db();
    let token = None;
    let mut session = deid_session_begin(&AppConfig::default(), db, token)
        .await
        .expect("disabled begin");
    assert!(!session.enabled());
    let out = prepare_ai_text(&mut session, DeidSubject::Adhoc, "原文 张三")
        .await
        .expect("passthrough");
    assert_eq!(out, "原文 张三");
    // 透传模式下 restore 不动任何占位符形态。
    assert_eq!(restore_ai_output(&session, "[[PERSON_1]]"), "[[PERSON_1]]");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn message_scope_detects_archives_then_cache_hit() {
    let (base_url, fake) = start_fake(FakeDeid {
        npu_active: true,
        npu_after: usize::MAX,
        health_calls: AtomicUsize::new(0),
        detect_calls: AtomicUsize::new(0),
        detect_failures: 0,
        needles: vec![
            ("alice@example.com".to_owned(), "EMAIL".to_owned()),
            ("张三".to_owned(), "PERSON".to_owned()),
            (
                "https://internal.example.com/list?token=abc".to_owned(),
                "URL".to_owned(),
            ),
        ],
        raw_entities: None,
    })
    .await;
    let (_dir, db) = temp_db();
    let message_id = insert_message(&db).await;
    let token = None;
    let mut session = deid_session_begin(&enabled_config(base_url, false), db.clone(), token)
        .await
        .expect("begin");
    assert!(session.enabled());

    let text = "主题：报价\n发件人：alice@example.com\n链接：https://internal.example.com/list?token=abc\n正文：\n张三 您好，张三 再见";
    let first = prepare_ai_text(&mut session, DeidSubject::Message { message_id }, text)
        .await
        .expect("first prepare");
    assert!(first.contains("[[EMAIL_1]]@example.com"), "{first}");
    assert!(first.contains("[[PERSON_1]]"), "{first}");
    // URL 呈 `scheme://host/[[URL_n]]` 部分保留形态，路径/查询串（token）不外发。
    assert!(
        first.contains("https://internal.example.com/[[URL_1]]"),
        "{first}"
    );
    assert!(!first.contains("token=abc"), "{first}");
    assert!(!first.contains("张三") && !first.contains("alice@example.com"));
    // 同一实体多处出现用同一占位符。
    assert_eq!(first.matches("[[PERSON_1]]").count(), 2);
    assert_eq!(fake.detect_calls.load(Ordering::SeqCst), 1);

    // 第二次同输入：命中档案，不再请求 detect，输出一致。
    let second = prepare_ai_text(&mut session, DeidSubject::Message { message_id }, text)
        .await
        .expect("second prepare");
    assert_eq!(first, second);
    assert_eq!(fake.detect_calls.load(Ordering::SeqCst), 1);

    // restore：本次用过的还原，幻觉占位符原样保留。
    let restored = restore_ai_output(&session, &format!("{first} [[PERSON_99]]"));
    assert!(restored.contains("张三"));
    assert!(restored.contains("alice@example.com"));
    // URL 占位符整体还原为完整原 URL。
    assert!(restored.contains("https://internal.example.com/list?token=abc"));
    assert!(restored.contains("[[PERSON_99]]"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn unreachable_service_fails_closed() {
    let (_dir, db) = temp_db();
    let token = None;
    // 端口 1 必然拒连 → health 失败 → 预热预算内轮询后仍 DEID_UNAVAILABLE。
    let error = deid_session_begin_within(
        &enabled_config("http://127.0.0.1:1".to_owned(), false),
        db,
        token,
        Duration::from_millis(80),
        Duration::from_millis(10),
    )
    .await
    .err()
    .expect("unreachable service must fail");
    assert!(
        matches!(error, AppError::Network { ref code, .. } if code == "DEID_UNAVAILABLE"),
        "unexpected error: {error}"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn degraded_service_rejected_unless_allowed() {
    for allow in [false, true] {
        let (base_url, _fake) = start_fake(FakeDeid {
            npu_active: false,
            npu_after: usize::MAX,
            health_calls: AtomicUsize::new(0),
            detect_calls: AtomicUsize::new(0),
            detect_failures: 0,
            needles: Vec::new(),
            raw_entities: None,
        })
        .await;
        let (_dir, db) = temp_db();
        let token = None;
        let result = deid_session_begin_within(
            &enabled_config(base_url, allow),
            db,
            token,
            Duration::from_millis(80),
            Duration::from_millis(10),
        )
        .await;
        if allow {
            result.expect("allow_degraded bypasses npu gate");
        } else {
            // 服务始终不就绪：等待预算耗尽 → DEID_WARMING_UP（可重试），
            // 不再立刻报 DEGRADED_REJECTED。
            let error = result.err().expect("never-ready service must fail");
            assert!(
                matches!(error, AppError::Network { ref code, .. } if code == "DEID_WARMING_UP"),
                "unexpected error: {error}"
            );
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn warming_service_becomes_ready_without_error() {
    // 前 2 次 health 报 npu_active=false（预热中），第 3 次起转 true →
    // begin 等待轮询后正常返回就绪会话，不报错。
    let (base_url, fake) = start_fake(FakeDeid {
        npu_active: false,
        npu_after: 2,
        health_calls: AtomicUsize::new(0),
        detect_calls: AtomicUsize::new(0),
        detect_failures: 0,
        needles: Vec::new(),
        raw_entities: None,
    })
    .await;
    let (_dir, db) = temp_db();
    let session = deid_session_begin_within(
        &enabled_config(base_url, false),
        db,
        None,
        Duration::from_secs(5),
        Duration::from_millis(10),
    )
    .await
    .expect("warming service should become ready");
    assert!(session.enabled());
    assert!(fake.health_calls.load(Ordering::SeqCst) >= 3);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn adhoc_scope_writes_dictionary_without_archive() {
    let (base_url, fake) = start_fake(FakeDeid {
        npu_active: true,
        npu_after: usize::MAX,
        health_calls: AtomicUsize::new(0),
        detect_calls: AtomicUsize::new(0),
        detect_failures: 0,
        needles: vec![("李四".to_owned(), "PERSON".to_owned())],
        raw_entities: None,
    })
    .await;
    let (_dir, db) = temp_db();
    let token = None;
    let mut session = deid_session_begin(&enabled_config(base_url, false), db.clone(), token)
        .await
        .expect("begin");

    let out = prepare_ai_text(&mut session, DeidSubject::Adhoc, "请回复李四")
        .await
        .expect("adhoc prepare");
    assert_eq!(out, "请回复[[PERSON_1]]");
    assert_eq!(fake.detect_calls.load(Ordering::SeqCst), 1);

    // 字典已写入；档案表无（任何 key 都查不到）。
    let found = db
        .read(|store| {
            Ok((
                store.deid_entity_lookup("PERSON", "李四")?.is_some(),
                store
                    .message_deid_get(&Uuid::new_v4().to_string(), "x")?
                    .is_some(),
            ))
        })
        .await
        .expect("read");
    assert!(found.0, "entity dictionary should contain 李四");
    assert!(!found.1, "Adhoc must not write message_deid archive");
}

#[test]
fn non_loopback_base_url_rejected() {
    // 非回环地址（含域名与公网 IP）一律拒绝保存 → DEID_BASE_URL_NOT_LOOPBACK。
    for url in [
        "https://deid.example.com",
        "http://8.8.8.8:8765",
        "http://192.168.1.10:8765",
    ] {
        let mut deid = mailbox_core::DeidConfig::default();
        let request = DeidConfigSetRequestDto {
            enabled: true,
            base_url: Some(url.to_owned()),
            timeout_secs: None,
            categories: None,
            min_score: None,
            allow_degraded: None,
            token: None,
            clear_token: None,
        };
        let error = apply_deid_config_request(&mut deid, &request)
            .expect_err("non-loopback base_url must be rejected");
        assert!(
            matches!(error, AppError::Validation { ref code, .. } if code == "DEID_BASE_URL_NOT_LOOPBACK"),
            "{url} unexpected error: {error}"
        );
    }
    // 回环地址接受。
    let mut deid = mailbox_core::DeidConfig::default();
    let ok = DeidConfigSetRequestDto {
        enabled: true,
        base_url: Some("http://localhost:9000".to_owned()),
        timeout_secs: None,
        categories: None,
        min_score: None,
        allow_degraded: None,
        token: None,
        clear_token: None,
    };
    apply_deid_config_request(&mut deid, &ok).expect("loopback accepted");
    assert_eq!(deid.base_url, "http://localhost:9000");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn status_dto_never_echoes_token() {
    // token 落 keyring；状态 DTO 序列化结果不含 token 字段。
    let secrets = RecordingSecretStore::empty();
    secrets
        .set_secret(&deid_token_target(), "super-secret-token")
        .expect("seed token");
    let status = deid_status_from_config(&AppConfig::default(), &secrets).await;
    assert!(status.has_token);
    let json = serde_json::to_string(&status).expect("status serializes");
    assert!(!json.contains("super-secret-token"));
    assert!(!json.contains("\"token\""));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn overlapping_spans_fail_closed() {
    // 服务返回互相重叠的 span（违约）→ prepare 报 DEID_PROTOCOL_MISMATCH，不送 LLM。
    let (base_url, fake) = start_fake(FakeDeid {
        npu_active: true,
        npu_after: usize::MAX,
        health_calls: AtomicUsize::new(0),
        detect_calls: AtomicUsize::new(0),
        detect_failures: 0,
        needles: Vec::new(),
        raw_entities: Some(vec![
            json!({"start": 0, "end": 4, "kind": "PERSON", "text": "abcd", "score": 1.0, "detector": "ner"}),
            json!({"start": 2, "end": 6, "kind": "PERSON", "text": "cdef", "score": 1.0, "detector": "ner"}),
        ]),
    })
    .await;
    let (_dir, db) = temp_db();
    let token = None;
    let mut session = deid_session_begin(&enabled_config(base_url, false), db, token)
        .await
        .expect("begin");
    let error = prepare_ai_text(&mut session, DeidSubject::Adhoc, "abcd")
        .await
        .expect_err("overlapping spans must fail");
    assert_eq!(fake.detect_calls.load(Ordering::SeqCst), 1);
    assert!(
        matches!(error, AppError::Network { ref code, .. } if code == "DEID_PROTOCOL_MISMATCH"),
        "unexpected error: {error}"
    );
}

// ==================== 鲁棒性加固测试 ====================

#[test]
fn breaker_scoped_per_base_url() {
    // 断路器按 base_url 隔离：A 故障不连坐 B，B 就绪也不误清 A。
    let url = "http://127.0.0.1:9/x-breaker-scope";
    note_deid_failure(url, AppError::deid_unavailable("cached outage"));
    assert!(deid_breaker_reject(url).is_some());
    assert!(deid_breaker_reject("http://127.0.0.1:8").is_none());
    note_deid_ready("http://127.0.0.1:8");
    assert!(
        deid_breaker_reject(url).is_some(),
        "他 url 就绪不应清本断路器"
    );
    note_deid_ready(url);
    assert!(deid_breaker_reject(url).is_none());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn breaker_rejects_begin_fast() {
    // 断路器打开时 begin 直接返回缓存错误，不再烧预热预算。
    let url = "http://127.0.0.1:9/x-breaker-fast-fail".to_owned();
    note_deid_failure(&url, AppError::deid_unavailable("cached outage"));
    let (_dir, db) = temp_db();
    let started = std::time::Instant::now();
    let error = deid_session_begin_within(
        &enabled_config(url, false),
        db,
        None,
        Duration::from_secs(30),
        Duration::from_millis(10),
    )
    .await
    .err()
    .expect("breaker must reject");
    assert!(
        started.elapsed() < Duration::from_secs(5),
        "断路器应快速失败，实际耗时 {:?}",
        started.elapsed()
    );
    assert!(
        matches!(error, AppError::Network { ref code, .. } if code == "DEID_UNAVAILABLE"),
        "unexpected error: {error}"
    );
}

#[test]
fn probe_addrs_cover_loopback_families() {
    use std::net::SocketAddr;
    assert_eq!(
        deid_probe_addrs("http://127.0.0.1:8765"),
        vec![SocketAddr::from(([127, 0, 0, 1], 8765))]
    );
    // localhost 与服务端 check_loopback 一致映射到 v4 回环。
    assert_eq!(
        deid_probe_addrs("http://localhost:9000/x"),
        vec![SocketAddr::from(([127, 0, 0, 1], 9000))]
    );
    // IPv6 回环按字面 IP 探测（旧实现硬编码 127.0.0.1 会漏判）。
    let v6 = deid_probe_addrs("http://[::1]:9000");
    assert_eq!(v6.len(), 1);
    assert!(v6[0].ip().is_loopback() && v6[0].is_ipv6());
    assert_eq!(v6[0].port(), 9000);
    // 非回环域名不产出探测地址。
    assert!(deid_probe_addrs("http://example.com:8765").is_empty());
}

#[test]
fn split_chunks_respect_limit_and_prefer_whitespace() {
    // 小输入不分片。
    assert_eq!(split_detect_chunks("短文本").len(), 1);
    // 超限输入：全部片段 ≤ 上限，拼接还原原文。
    let mut text = "邮".repeat(DEID_DETECT_CHUNK_CHARS + 50_000);
    text.push_str(" 末尾空格前的词 ");
    let chunks = split_detect_chunks(&text);
    assert!(chunks.len() >= 2);
    for chunk in &chunks {
        assert!(chunk.chars().count() <= DEID_DETECT_CHUNK_CHARS);
    }
    assert_eq!(chunks.concat(), text);
    // 切口优先空白后：纯空白边界场景下首片以空白结尾（不含腰斩的半个词）。
    let padded = format!(
        "{}{}",
        "词".repeat(DEID_DETECT_CHUNK_CHARS - 10),
        " \n尾巴部分".repeat(3)
    );
    let chunks = split_detect_chunks(&padded);
    assert!(chunks.len() >= 2);
    assert_eq!(chunks.concat(), padded);
}

#[test]
fn ansi_escape_sequences_are_stripped() {
    assert_eq!(strip_ansi("\u{1b}[31m红色\u{1b}[0m正常"), "红色正常");
    assert_eq!(strip_ansi("\u{1b}[1;32minfo\u{1b}[m x"), "info x");
    assert_eq!(strip_ansi("纯文本"), "纯文本");
    assert!(strip_ansi("\u{1b}[38;5;196m彩色").contains("彩色"));
}

#[test]
fn spawn_backoff_grows_and_caps() {
    assert_eq!(spawn_backoff(0), Duration::from_mins(1));
    assert_eq!(spawn_backoff(1), Duration::from_mins(1));
    assert_eq!(spawn_backoff(2), Duration::from_mins(2));
    assert_eq!(spawn_backoff(3), Duration::from_mins(4));
    assert_eq!(spawn_backoff(10), Duration::from_mins(10));
}

#[test]
fn recoverable_errors_are_limited_to_transient() {
    assert!(deid_recoverable(&AppError::deid_unavailable("boom")));
    assert!(deid_recoverable(&AppError::Auth {
        code: "DEID_UNAUTHORIZED".to_owned(),
        message: "x".to_owned(),
        retryable: false,
    }));
    assert!(!deid_recoverable(&AppError::validation(
        "DEID_INPUT_TOO_LARGE",
        "too big"
    )));
    assert!(!deid_recoverable(&AppError::deid_protocol_mismatch("bad")));
    assert!(!deid_recoverable(&AppError::deid_warming_up("warming")));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn detect_transient_failure_retries_once() {
    // 首次 detect 503（服务瞬断）→ 恢复路径重等就绪并重试成功。
    let (base_url, fake) = start_fake(FakeDeid {
        npu_active: true,
        npu_after: usize::MAX,
        health_calls: AtomicUsize::new(0),
        detect_calls: AtomicUsize::new(0),
        detect_failures: 1,
        needles: vec![("张三".to_owned(), "PERSON".to_owned())],
        raw_entities: None,
    })
    .await;
    let (_dir, db) = temp_db();
    let mut session = deid_session_begin(&enabled_config(base_url, false), db, None)
        .await
        .expect("begin");
    let out = prepare_ai_text(&mut session, DeidSubject::Adhoc, "找张三")
        .await
        .expect("retry should succeed");
    assert!(out.contains("[[PERSON_1]]"), "{out}");
    assert_eq!(fake.detect_calls.load(Ordering::SeqCst), 2);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn detect_persistent_failure_surfaces_error() {
    // detect 持续 503 → 恢复重试后仍失败，错误原样上抛（不无限重试）。
    let (base_url, fake) = start_fake(FakeDeid {
        npu_active: true,
        npu_after: usize::MAX,
        health_calls: AtomicUsize::new(0),
        detect_calls: AtomicUsize::new(0),
        detect_failures: usize::MAX,
        needles: vec![("张三".to_owned(), "PERSON".to_owned())],
        raw_entities: None,
    })
    .await;
    let (_dir, db) = temp_db();
    let mut session = deid_session_begin(&enabled_config(base_url, false), db, None)
        .await
        .expect("begin");
    let error = prepare_ai_text(&mut session, DeidSubject::Adhoc, "找张三")
        .await
        .expect_err("persistent failure must surface");
    // 恰好两次调用（首发 + 一次恢复重试），第三次不出现。
    assert_eq!(fake.detect_calls.load(Ordering::SeqCst), 2);
    assert!(
        matches!(error, AppError::Network { ref code, .. } if code == "DEID_UNAVAILABLE"),
        "unexpected error: {error}"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn oversized_input_is_chunked_and_merged() {
    // 超 150k 字符输入分片 detect：实体 offset 平移回全局坐标后能正确渲染。
    let (base_url, fake) = start_fake(FakeDeid {
        npu_active: true,
        npu_after: usize::MAX,
        health_calls: AtomicUsize::new(0),
        detect_calls: AtomicUsize::new(0),
        detect_failures: 0,
        needles: vec![
            ("a@b.co".to_owned(), "EMAIL".to_owned()),
            ("张三".to_owned(), "PERSON".to_owned()),
        ],
        raw_entities: None,
    })
    .await;
    let (_dir, db) = temp_db();
    let mut session = deid_session_begin(&enabled_config(base_url, false), db, None)
        .await
        .expect("begin");
    // 构造 >150k 字符文本：needle 落在第二片内（空白切口保证不腰斩）。
    let text = format!(
        "{} 请联系 a@b.co 咨询 {}\n张三收",
        "邮".repeat(DEID_DETECT_CHUNK_CHARS - 20),
        "件".repeat(60_000)
    );
    let out = prepare_ai_text(&mut session, DeidSubject::Adhoc, &text)
        .await
        .expect("chunked detect");
    assert!(
        out.contains("[[EMAIL_1]]@b.co"),
        "实体应被分片命中并平移坐标"
    );
    assert!(out.contains("[[PERSON_1]]"));
    assert!(!out.contains("a@b.co") && !out.contains("张三"));
    assert_eq!(fake.detect_calls.load(Ordering::SeqCst), 2, "应恰好两片");
}

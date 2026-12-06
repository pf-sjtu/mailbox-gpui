use super::{ApiError, AuditEntry, Reply, confirm::Confirmations, lock, methods};
use crate::platform::{AppEvent, AppHost};
use axum::{
    Json, Router,
    body::{Body, to_bytes},
    extract::State,
    http::{HeaderMap, Request, StatusCode, header},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use mailbox_core::AppPaths;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::VecDeque,
    io::{self, Write as _},
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
};
use subtle::ConstantTimeEq as _;
use uuid::Uuid;

const VERSION: u32 = 1;
const BODY_LIMIT: usize = 8 * 1024 * 1024;

#[cfg(test)]
mod profile_tests;
#[cfg(test)]
mod tests;

pub(super) fn endpoint_path(paths: &AppPaths) -> PathBuf {
    paths.config_dir().join("agent-api.json")
}

#[derive(Serialize)]
struct Endpoint<'a> {
    version: u32,
    port: u16,
    token: &'a str,
    pid: u32,
}

fn publish(path: &Path, port: u16, token: &str) -> io::Result<()> {
    let parent = path.parent().ok_or(io::ErrorKind::InvalidInput)?;
    std::fs::create_dir_all(parent)?;
    let mut staged = tempfile::NamedTempFile::new_in(parent)?;
    serde_json::to_writer(
        &mut staged,
        &Endpoint {
            version: VERSION,
            port,
            token,
            pid: std::process::id(),
        },
    )?;
    staged.flush()?;
    staged.as_file().sync_all()?;
    staged.persist(path)?;
    Ok(())
}

fn new_token() -> String {
    use base64::Engine as _;
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(rand::random::<[u8; 32]>())
}

pub(super) struct Api {
    pub paths: AppPaths,
    pub host: AppHost,
    pub confirmations: Confirmations,
    token: Mutex<String>,
    port: u16,
    active: AtomicBool,
    observe_only: bool,
    audit: Arc<Mutex<VecDeque<AuditEntry>>>,
}

impl Api {
    pub(super) fn check_active(&self) -> Result<(), ApiError> {
        if !self.active.load(Ordering::Acquire) {
            return Err(ApiError::unavailable());
        }
        crate::require_app_unlocked_at(&self.paths).map_err(|_| ApiError::locked())
    }
}

/// 持有本机回环端口及端点文件。释放时关闭接口并撤销待确认请求。
pub struct Listener {
    api: Arc<Api>,
    task: tokio::task::JoinHandle<()>,
}

impl Listener {
    /// 启动指定资料目录的接口。每个目录只允许一个宿主持有。
    ///
    /// # Errors
    ///
    /// 监听端口或原子发布端点文件失败时返回错误。
    pub fn start(paths: AppPaths, host: AppHost, observe_only: bool) -> io::Result<Self> {
        Self::start_with_audit(paths, host, observe_only, Arc::default())
    }

    pub(super) fn start_with_audit(
        paths: AppPaths,
        host: AppHost,
        observe_only: bool,
        audit: Arc<Mutex<VecDeque<AuditEntry>>>,
    ) -> io::Result<Self> {
        let socket = std::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0))?;
        socket.set_nonblocking(true)?;
        let port = socket.local_addr()?.port();
        let listener = {
            let _runtime = host.runtime_handle().enter();
            tokio::net::TcpListener::from_std(socket)?
        };
        let token = new_token();
        publish(&endpoint_path(&paths), port, &token)?;
        let api = Arc::new(Api {
            paths,
            host,
            port,
            observe_only,
            audit,
            token: Mutex::new(token),
            active: AtomicBool::new(true),
            confirmations: Confirmations::default(),
        });
        let router = Router::new()
            .route("/v1/health", get(health))
            .route("/v1/call", post(call))
            .with_state(api.clone());
        let task = api.host.runtime_handle().spawn(async move {
            let _ = axum::serve(listener, router).await;
        });
        Ok(Self { api, task })
    }

    /// 当前绑定端口。
    #[must_use]
    pub fn port(&self) -> u16 {
        self.api.port
    }

    /// 原子更新文件并撤销旧令牌。
    ///
    /// # Errors
    ///
    /// 端点文件无法更新时保留旧令牌。
    pub fn rotate(&self) -> io::Result<()> {
        let next = new_token();
        let mut token = lock(&self.api.token);
        publish(&endpoint_path(&self.api.paths), self.port(), &next)?;
        *token = next;
        drop(token);
        self.cancel_pending(ApiError::new(
            "UNAUTHORIZED",
            "The local access token was rotated.",
        ));
        Ok(())
    }

    pub(super) fn pending(&self) -> Option<super::PendingConfirmation> {
        self.api.confirmations.first()
    }

    pub(super) fn resolve(&self, id: Uuid, decision: super::ConfirmationDecision) -> bool {
        self.api.confirmations.resolve(id, decision)
    }

    pub(super) fn cancel_pending(&self, error: ApiError) {
        if self.api.confirmations.cancel_all(error) {
            self.api.host.emit(AppEvent::AgentConfirmChanged);
        }
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        self.api.active.store(false, Ordering::Release);
        self.cancel_pending(ApiError::unavailable());
        self.task.abort();
        let _ = std::fs::remove_file(endpoint_path(&self.api.paths));
    }
}

fn allowed_host(api: &Api, headers: &HeaderMap) -> bool {
    if headers.contains_key(header::ORIGIN) || headers.get_all(header::HOST).iter().count() != 1 {
        return false;
    }
    headers
        .get(header::HOST)
        .and_then(|host| host.to_str().ok())
        .and_then(|host| host.parse::<axum::http::uri::Authority>().ok())
        .is_some_and(|authority| {
            authority.port_u16() == Some(api.port)
                && matches!(authority.host(), "127.0.0.1" | "localhost")
        })
}

fn authorized(api: &Api, headers: &HeaderMap) -> bool {
    let given = headers
        .get(header::AUTHORIZATION)
        .and_then(|header| header.to_str().ok())
        .and_then(|header| header.strip_prefix("Bearer "))
        .unwrap_or("");
    let token = lock(&api.token);
    bool::from(given.as_bytes().ct_eq(token.as_bytes()))
}

fn origin_denied() -> Response {
    failure(
        StatusCode::FORBIDDEN,
        ApiError::new("FORBIDDEN_ORIGIN", "Use the Mailbox CLI on this device."),
    )
}

#[derive(Deserialize)]
struct HealthQuery {
    nonce: Option<String>,
}

/// 证明本实例持有端点文件中的令牌：`base64url(sha256(token ":" nonce))`。
/// CLI 先验证该证明再发送令牌，防止残留端点文件把令牌和邮件参数交给占用同端口的其他进程。
pub(super) fn token_proof(token: &str, nonce: &str) -> String {
    use base64::Engine as _;
    use sha2::{Digest as _, Sha256};
    let digest = Sha256::digest(format!("{token}:{nonce}").as_bytes());
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(digest)
}

async fn health(
    State(api): State<Arc<Api>>,
    headers: HeaderMap,
    axum::extract::Query(query): axum::extract::Query<HealthQuery>,
) -> Response {
    if !allowed_host(&api, &headers) {
        return origin_denied();
    }
    if !api.active.load(Ordering::Acquire) {
        return failure(StatusCode::SERVICE_UNAVAILABLE, ApiError::unavailable());
    }
    let proof = query
        .nonce
        .filter(|nonce| (16..=128).contains(&nonce.len()))
        .map(|nonce| token_proof(&lock(&api.token), &nonce));
    Json(json!({"ok":true,"version":VERSION,"proof":proof})).into_response()
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Call {
    method: String,
    #[serde(default = "empty_params")]
    params: Value,
}

fn empty_params() -> Value {
    json!({})
}

async fn call(State(api): State<Arc<Api>>, request: Request<Body>) -> Response {
    let (parts, body) = request.into_parts();
    if !allowed_host(&api, &parts.headers) {
        return origin_denied();
    }
    if !authorized(&api, &parts.headers) {
        return unauthorized();
    }
    let Ok(bytes) = to_bytes(body, BODY_LIMIT).await else {
        return failure(
            StatusCode::PAYLOAD_TOO_LARGE,
            ApiError::new(
                "PAYLOAD_TOO_LARGE",
                "Request exceeds 8 MiB or is incomplete.",
            ),
        );
    };
    // 上传期间令牌可能轮换。
    if !authorized(&api, &parts.headers) {
        return unauthorized();
    }
    let Ok(call) = serde_json::from_slice::<Call>(&bytes) else {
        return failure(StatusCode::BAD_REQUEST, ApiError::invalid());
    };
    let method = methods::find(&call.method);
    let result = match (api.check_active(), method) {
        (Err(error), _) => Err(error),
        (Ok(()), None) => Err(ApiError::new(
            "METHOD_NOT_FOUND",
            "Run mailbox-agent methods to list supported operations.",
        )),
        (Ok(()), Some(method)) if api.observe_only && method.write => Err(ApiError::new(
            "OBSERVE_ONLY",
            "Mailbox is running in read-only observation mode.",
        )),
        (Ok(()), Some(method)) => methods::dispatch(&api, method, call.params).await,
    };
    let result = if method.is_some_and(|method| !method.write) && result.is_ok() {
        api.check_active().and(result)
    } else {
        result
    };
    {
        let mut audit = lock(&api.audit);
        if audit.len() == 200 {
            audit.pop_front();
        }
        let error_code = match &result {
            Ok(data) if data["status"] == "rejected" => Some("USER_REJECTED"),
            Ok(data) if data["status"] == "timeout" => Some("CONFIRMATION_TIMEOUT"),
            Ok(_) => None,
            Err(error) => Some(error.code),
        };
        audit.push_back(AuditEntry {
            time: chrono::Utc::now(),
            method: method.map_or("unknown", |method| method.name),
            ok: error_code.is_none(),
            error_code,
        });
    }
    api.host.emit(AppEvent::AgentAuditChanged);
    response(result)
}

fn response(result: Reply) -> Response {
    match result {
        Ok(data) => Json(json!({"ok":true,"data":data})).into_response(),
        Err(error) => failure(StatusCode::OK, error),
    }
}

fn failure(status: StatusCode, error: ApiError) -> Response {
    (status, Json(json!({"ok":false,"error":error}))).into_response()
}

fn unauthorized() -> Response {
    failure(
        StatusCode::UNAUTHORIZED,
        ApiError::new(
            "UNAUTHORIZED",
            "Reload the current local endpoint by running mailbox-agent again.",
        ),
    )
}

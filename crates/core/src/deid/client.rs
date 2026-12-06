use super::*;
use crate::DeidConfig;
use reqwest::{Client, StatusCode, Url};
use serde_json::{Value, json};
use std::net::IpAddr;

/// 客户端支持的脱敏协议主版本；服务端 `protocol_version` 的 major 必须等于它。
pub const DEID_PROTOCOL_MAJOR: u32 = 1;

/// `GET /v1/health` 响应。
#[derive(Debug, Clone, PartialEq)]
pub struct DeidHealth {
    /// 服务状态（如 `ok` / `degraded`）。
    pub status: Option<String>,
    /// 协议版本（已规范化为字符串，如 `1.0`）。
    pub protocol_version: String,
    /// NER 模型版本。
    pub model_version: Option<String>,
    /// 合并策略版本；用于 `message_deid` 档案兼容性判断。
    pub policy_version: Option<String>,
    /// NPU 是否真正生效（自检零 CPU 回退节点）。
    pub npu_active: Option<bool>,
    /// 服务是否处于降级（仅规则层）状态。
    pub degraded: Option<bool>,
    /// 规则层版本。
    pub rules_version: Option<String>,
}

/// `/v1/detect` 返回的单个实体 span（`start`/`end` 为 Unicode 字符偏移，左闭右开）。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct DeidEntity {
    /// 起始字符偏移（含）。
    pub start: u32,
    /// 结束字符偏移（不含）。
    pub end: u32,
    /// 大写类别枚举名（`PERSON` / `EMAIL` / `URL` 等）。
    pub kind: String,
    /// 命中片段原文。
    pub text: String,
    /// 置信分（规则层固定 1.0）。
    pub score: f32,
    /// 来源检测层：`rule` 或 `ner`。
    pub detector: String,
    /// 部分保留切分点：`EMAIL` 的 `local_end`（`@` 位置）或 `URL` 的 `host_end`；
    /// 其他类别与服务端缺省该字段时为 0。
    #[serde(default)]
    pub split: u32,
}

/// `POST /v1/detect` 响应。
#[derive(Debug, Clone, PartialEq)]
pub struct DeidDetectResponse {
    /// 按 `start` 升序、互不重叠的实体 span。
    pub entities: Vec<DeidEntity>,
    /// 协议版本（已规范化为字符串）。
    pub protocol_version: String,
    /// NER 模型版本。
    pub model_version: Option<String>,
    /// 合并策略版本。
    pub policy_version: Option<String>,
    /// NPU 是否生效。
    pub npu_active: Option<bool>,
    /// 服务是否处于降级态（仅规则层）。
    pub degraded: Option<bool>,
    /// 服务端耗时（毫秒）。
    pub latency_ms: Option<f64>,
}

/// 服务端 wire 形态：`local_end` / `host_end` / `split` 三选一承载切分点。
#[derive(Deserialize)]
struct WireEntity {
    start: u32,
    end: u32,
    kind: String,
    text: String,
    score: f32,
    detector: String,
    #[serde(default)]
    local_end: Option<u32>,
    #[serde(default)]
    host_end: Option<u32>,
    #[serde(default)]
    split: Option<u32>,
}

impl From<WireEntity> for DeidEntity {
    fn from(wire: WireEntity) -> Self {
        // 服务端 split/local_end/host_end 是全文绝对 char 偏移；客户端渲染约定为
        // span 内相对偏移，这里转换。越界（不含 start < split <= end）清零走兜底渲染。
        let absolute = wire.split.or(wire.local_end).or(wire.host_end);
        let split = absolute
            .filter(|s| *s > wire.start && *s <= wire.end)
            .map_or(0, |s| s - wire.start);
        Self {
            start: wire.start,
            end: wire.end,
            kind: wire.kind,
            text: wire.text,
            score: wire.score,
            detector: wire.detector,
            split,
        }
    }
}

#[derive(Deserialize)]
struct WireHealth {
    #[serde(default)]
    status: Option<String>,
    /// 必填；容忍字符串或数字形态。
    protocol_version: Value,
    #[serde(default)]
    model_version: Option<String>,
    #[serde(default)]
    policy_version: Option<String>,
    #[serde(default)]
    npu_active: Option<bool>,
    #[serde(default)]
    degraded: Option<bool>,
    #[serde(default)]
    rules_version: Option<String>,
}

#[derive(Deserialize)]
struct WireDetectResponse {
    entities: Vec<WireEntity>,
    protocol_version: Value,
    #[serde(default)]
    model_version: Option<String>,
    #[serde(default)]
    policy_version: Option<String>,
    #[serde(default)]
    npu_active: Option<bool>,
    #[serde(default)]
    degraded: Option<bool>,
    #[serde(default)]
    latency_ms: Option<f64>,
}

/// 本地脱敏服务客户端。只打回环地址，强制直连不走系统代理。
#[derive(Debug, Clone)]
pub struct DeidClient {
    base_url: Url,
    timeout: Duration,
    token: Option<String>,
    client: Client,
}

impl DeidClient {
    /// 构造客户端；`base_url` 必须是 `http`/`https` 回环地址，否则
    /// 返回 `DEID_BASE_URL_NOT_LOOPBACK`。
    ///
    /// # Errors
    ///
    /// 当 `base_url` 非法、非 http(s) 或非回环地址，或 HTTP 客户端构造失败时返回错误。
    pub fn new(base_url: &str, timeout: Duration, token: Option<String>) -> AppResult<Self> {
        let base_url = Url::parse(base_url.trim()).map_err(|error| {
            AppError::deid_base_url_not_loopback(format!("invalid deid base_url: {error}"))
        })?;
        ensure_loopback(&base_url)?;
        let client = Client::builder()
            .timeout(timeout)
            // 回环服务强制直连，避免系统代理把本机请求送走或拦截。
            .no_proxy()
            .build()
            .map_err(|error| AppError::deid_unavailable(format!("deid client build: {error}")))?;
        Ok(Self {
            base_url,
            timeout,
            token,
            client,
        })
    }

    /// 从应用配置构造客户端。
    ///
    /// # Errors
    ///
    /// 同 [`DeidClient::new`]。
    pub fn from_config(config: &DeidConfig, token: Option<String>) -> AppResult<Self> {
        Self::new(
            &config.base_url,
            Duration::from_secs(config.timeout_secs),
            token,
        )
    }

    /// `GET /v1/health`；不需要 token。
    ///
    /// # Errors
    ///
    /// 服务不可达/超时/非 2xx → `DEID_UNAVAILABLE`；响应缺 `protocol_version`
    /// 或主版本不等于 [`DEID_PROTOCOL_MAJOR`] → `DEID_PROTOCOL_MISMATCH`。
    pub async fn health(&self) -> AppResult<DeidHealth> {
        let body = self
            .send(self.client.get(self.endpoint("v1/health")))
            .await?;
        let wire: WireHealth = serde_json::from_str(&body).map_err(|error| {
            protocol_mismatch(format!("health response is not valid JSON: {error}"))
        })?;
        let protocol_version = checked_protocol_version(&wire.protocol_version)?;
        Ok(DeidHealth {
            status: wire.status,
            protocol_version,
            model_version: wire.model_version,
            policy_version: wire.policy_version,
            npu_active: wire.npu_active,
            degraded: wire.degraded,
            rules_version: wire.rules_version,
        })
    }

    /// `POST /v1/detect`。`categories` 为空表示全部类别；`min_score` 为
    /// `None` 时用服务端默认值。有 token 时携带 `Authorization: Bearer`。
    ///
    /// # Errors
    ///
    /// 服务不可达/超时/非 2xx → `DEID_UNAVAILABLE`；401/403 → `DEID_UNAUTHORIZED`；
    /// 输入类拒绝（`DEID_INPUT_TOO_LARGE`/`DEID_BAD_REQUEST`）→ 不可重试校验错误；
    /// 响应缺 `protocol_version` 或主版本不兼容 → `DEID_PROTOCOL_MISMATCH`。
    pub async fn detect(
        &self,
        text: &str,
        categories: &[String],
        min_score: Option<f32>,
    ) -> AppResult<DeidDetectResponse> {
        let mut payload = json!({ "text": text });
        if !categories.is_empty() {
            payload["categories"] = json!(categories);
        }
        if let Some(min_score) = min_score {
            payload["min_score"] = json!(min_score);
        }
        let mut builder = self
            .client
            .post(self.endpoint("v1/detect"))
            .header("content-type", "application/json")
            // 大文本 NER 推理耗时随规模线性增长，按请求覆盖超时；
            // 小输入仍用配置的 timeout_secs（健康探测不受影响）。
            .timeout(detect_timeout(self.timeout, text.chars().count()))
            .body(payload.to_string());
        if let Some(token) = &self.token {
            builder = builder.bearer_auth(token);
        }
        let body = self.send(builder).await?;
        let wire: WireDetectResponse = serde_json::from_str(&body).map_err(|error| {
            protocol_mismatch(format!("detect response is not valid JSON: {error}"))
        })?;
        let protocol_version = checked_protocol_version(&wire.protocol_version)?;
        Ok(DeidDetectResponse {
            entities: wire.entities.into_iter().map(DeidEntity::from).collect(),
            protocol_version,
            model_version: wire.model_version,
            policy_version: wire.policy_version,
            npu_active: wire.npu_active,
            degraded: wire.degraded,
            latency_ms: wire.latency_ms,
        })
    }

    /// 已校验的回环 base URL。
    #[must_use]
    pub fn base_url(&self) -> &Url {
        &self.base_url
    }

    /// 请求超时。
    #[must_use]
    pub const fn timeout(&self) -> Duration {
        self.timeout
    }

    /// 是否配置了 Bearer token（不回显内容）。
    #[must_use]
    pub fn has_token(&self) -> bool {
        self.token.is_some()
    }

    /// 拼接 `v1/...` 端点；base 带路径时保持其后追加。
    fn endpoint(&self, path: &str) -> Url {
        let mut base = self.base_url.clone();
        if !base.path().ends_with('/') {
            let joined = format!("{}/", base.path());
            base.set_path(&joined);
        }
        base.join(path)
            .expect("base_url 已校验为合法回环 URL，固定相对路径必然可拼接")
    }

    /// 发送请求并做统一状态码/错误映射，返回响应体文本。
    async fn send(&self, builder: reqwest::RequestBuilder) -> AppResult<String> {
        let response = builder.send().await.map_err(|error| {
            // 分类传输失败：连接拒绝（服务未监听/已退出）与超时语义不同，
            // 分别给托管方和用户可读的线索。
            let detail = if error.is_connect() {
                format!("无法连接脱敏服务（未监听或已退出）: {error}")
            } else if error.is_timeout() {
                format!("脱敏服务响应超时: {error}")
            } else {
                format!("脱敏服务请求失败: {error}")
            };
            deid_unavailable(detail)
        })?;
        let status = response.status();
        let body = response
            .text()
            .await
            .map_err(|error| deid_unavailable(format!("deid response read failed: {error}")))?;
        if status == StatusCode::UNAUTHORIZED || status == StatusCode::FORBIDDEN {
            return Err(AppError::Auth {
                code: "DEID_UNAUTHORIZED".to_owned(),
                message: "deid service rejected bearer token".to_owned(),
                retryable: false,
            });
        }
        if !status.is_success() {
            // 服务结构化错误体形如 {"code": "DEID_INPUT_TOO_LARGE"}，只取 code 不取内容。
            let server_code = serde_json::from_str::<Value>(&body)
                .ok()
                .and_then(|value| value.get("code").and_then(Value::as_str).map(str::to_owned))
                .unwrap_or_else(|| "DEID_HTTP_ERROR".to_owned());
            // 输入侧拒绝重试无意义（不会自愈），映射为不可重试校验错误。
            if matches!(
                server_code.as_str(),
                "DEID_INPUT_TOO_LARGE" | "DEID_BAD_REQUEST"
            ) {
                return Err(AppError::validation(
                    server_code.clone(),
                    format!("deid service rejected request ({server_code})"),
                ));
            }
            return Err(deid_unavailable(format!(
                "deid service returned HTTP {status} ({server_code})"
            )));
        }
        Ok(body)
    }
}

/// detect 单请求超时：小输入用配置值；`>20k` 字符的输入按约 2k 字符/秒的
/// 保守吞吐底线放宽（NER 分桶推理随文本规模线性变慢），封顶 10min。
pub(crate) fn detect_timeout(base: Duration, text_chars: usize) -> Duration {
    const SCALE_FLOOR: usize = 20_000;
    if text_chars <= SCALE_FLOOR {
        return base;
    }
    let scaled = Duration::from_secs(30)
        + Duration::from_secs(u64::try_from(text_chars / 2_000).unwrap_or(0));
    base.max(scaled).min(Duration::from_mins(10))
}

/// 校验 URL 只允许回环地址：`127.0.0.0/8`、`::1` 或 `localhost`（大小写不敏感）。
fn ensure_loopback(url: &Url) -> AppResult<()> {
    let scheme_ok = matches!(url.scheme(), "http" | "https");
    let host_ok = url.host_str().is_some_and(|host| {
        // IPv6 的 host_str 带方括号（`[::1]`），剥掉后再按 IP 解析。
        let bare = host
            .strip_prefix('[')
            .and_then(|h| h.strip_suffix(']'))
            .unwrap_or(host);
        bare.eq_ignore_ascii_case("localhost")
            || bare.parse::<IpAddr>().is_ok_and(|ip| ip.is_loopback())
    });
    if scheme_ok && host_ok {
        Ok(())
    } else {
        Err(AppError::deid_base_url_not_loopback(format!(
            "deid base_url must be a loopback http(s) address, got {url}"
        )))
    }
}

/// 解析并校验 `protocol_version`：接受 `"1.0"`、`"1"` 或数字 `1`，主版本必须等于
/// [`DEID_PROTOCOL_MAJOR`]。返回规范化字符串形态。
fn checked_protocol_version(value: &Value) -> AppResult<String> {
    let normalized = match value {
        Value::String(text) => text.trim().to_owned(),
        Value::Number(number) => number.to_string(),
        _ => String::new(),
    };
    let major = normalized
        .trim_start_matches(['v', 'V'])
        .split('.')
        .next()
        .and_then(|part| part.parse::<u32>().ok());
    match major {
        Some(major) if major == DEID_PROTOCOL_MAJOR => Ok(normalized),
        _ => Err(protocol_mismatch(format!(
            "deid protocol_version {normalized:?} is incompatible with client major {DEID_PROTOCOL_MAJOR}"
        ))),
    }
}

fn deid_unavailable(message: impl Into<String>) -> AppError {
    AppError::deid_unavailable(message)
}

fn protocol_mismatch(message: impl Into<String>) -> AppError {
    AppError::deid_protocol_mismatch(message)
}

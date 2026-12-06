use super::*;
use std::time::Duration;

const RESPONSE_LIMIT: usize = 64 * 1024 * 1024;
const DETAIL_LIMIT: usize = 48 * 1024 * 1024;
const HEADER_LIMIT: usize = 64 * 1024;

fn invalid() -> AppError {
    AppError::validation("TEMPMAIL_GLOBAL_RESPONSE_INVALID", "全局收件箱响应格式无效")
}
fn over_limit() -> AppError {
    AppError::validation(
        "TEMPMAIL_GLOBAL_READ_LIMIT",
        "全局收件箱内容超过安全读取上限",
    )
}

impl TempMailClient {
    /// 全局管理员只读客户端：仅 HTTPS 根地址，不跟随重定向外发管理员口令。
    ///
    /// # Errors
    /// 地址不是安全 HTTPS 根地址或 HTTP 客户端无法创建时返回错误。
    pub fn with_global_admin_base_url(base: &str) -> AppResult<Self> {
        let url = reqwest::Url::parse(base).map_err(|_| invalid())?;
        if url.scheme() != "https"
            || url.host_str().is_none()
            || !url.username().is_empty()
            || url.password().is_some()
            || url.query().is_some()
            || url.fragment().is_some()
            || !matches!(url.path(), "" | "/")
        {
            return Err(AppError::validation(
                "TEMPMAIL_GLOBAL_HTTPS_REQUIRED",
                "全局收件箱需要有效的 HTTPS Worker 根地址",
            ));
        }
        let http = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .connect_timeout(Duration::from_secs(12))
            .timeout(Duration::from_secs(25))
            .pool_idle_timeout(Duration::from_secs(5))
            .user_agent("MailboxDesktop/0.1")
            .build()
            .map_err(|_| invalid())?;
        Ok(Self::new(
            TempMailServiceConfig {
                worker_base_url: url.as_str().trim_end_matches('/').to_owned(),
            },
            http,
        ))
    }

    /// 全站只读分页，仅返回解析后的头信息；不保留邮件正文。
    ///
    /// # Errors
    /// 认证、网络、容量限制或分页字段校验失败时返回脱敏错误。
    pub async fn admin_global_mails(
        &self,
        admin: &str,
        limit: u32,
        offset: u32,
    ) -> AppResult<TempMailAdminPage<TempMailMessage>> {
        let rows = self.global_page(admin, limit, offset).await?;
        let mut results = Vec::with_capacity(rows.len());
        for mut item in rows {
            validate_mail(&item)?;
            if let Some(serde_json::Value::String(mut raw)) =
                item.get_mut("raw").map(serde_json::Value::take)
            {
                let mut end = raw.len().min(HEADER_LIMIT);
                while !raw.is_char_boundary(end) {
                    end -= 1;
                }
                raw.truncate(end);
                item["raw"] = serde_json::Value::String(raw);
            }
            let mut mail = parse_mail_item(&item).ok_or_else(invalid)?;
            mail.raw.clear();
            mail.subject = mail.subject.chars().take(1024).collect();
            mail.source = mail.source.chars().take(1024).collect();
            results.push(mail);
        }
        Ok(TempMailAdminPage { count: -1, results })
    }

    /// 新版按 ID 读取；旧版仅在当前页回找同 ID，不扩大扫描或请求地址 JWT。
    ///
    /// # Errors
    /// 认证、网络、容量、邮件身份校验失败或当前页没有目标时返回错误。
    pub async fn admin_global_mail_detail(
        &self,
        admin: &str,
        id: i64,
        limit: u32,
        offset: u32,
    ) -> AppResult<TempMailMessage> {
        if id <= 0 {
            return Err(invalid());
        }
        let value = if let Some(value) = self
            .global_json(admin, &format!("/admin/mails/{id}"), true)
            .await?
        {
            value
        } else {
            self.global_page(admin, limit, offset)
                .await?
                .into_iter()
                .find(|item| item.get("id").and_then(serde_json::Value::as_i64) == Some(id))
                .ok_or_else(|| AppError::NotFound {
                    code: "TEMPMAIL_GLOBAL_MESSAGE_MISSING".to_owned(),
                    message: "邮件不在当前分页，请刷新列表".to_owned(),
                })?
        };
        let item = value
            .get("mail")
            .or_else(|| value.get("result"))
            .unwrap_or(&value);
        validate_mail(item)?;
        if item.get("id").and_then(serde_json::Value::as_i64) != Some(id) {
            return Err(invalid());
        }
        if item["raw"].as_str().ok_or_else(invalid)?.len() > DETAIL_LIMIT {
            return Err(over_limit());
        }
        parse_mail_item(item).ok_or_else(invalid)
    }

    async fn global_page(
        &self,
        admin: &str,
        limit: u32,
        offset: u32,
    ) -> AppResult<Vec<serde_json::Value>> {
        if !(1..=20).contains(&limit) {
            return Err(invalid());
        }
        let mut value = self
            .global_json(
                admin,
                &format!("/admin/mails?limit={limit}&offset={offset}"),
                false,
            )
            .await?
            .ok_or_else(invalid)?;
        let key = ["results", "items", "mails", "data"]
            .into_iter()
            .find(|key| value.get(*key).is_some())
            .ok_or_else(invalid)?;
        let rows = value
            .get_mut(key)
            .and_then(serde_json::Value::as_array_mut)
            .ok_or_else(invalid)?;
        if rows.len() > limit as usize {
            return Err(invalid());
        }
        let mut ids = std::collections::HashSet::new();
        for item in rows.iter() {
            validate_mail(item)?;
            if !ids.insert(item["id"].as_i64()) {
                return Err(invalid());
            }
        }
        Ok(std::mem::take(rows))
    }

    async fn global_json(
        &self,
        admin: &str,
        path: &str,
        legacy: bool,
    ) -> AppResult<Option<serde_json::Value>> {
        if admin.trim().is_empty() {
            return Err(AppError::validation(
                "TEMPMAIL_ADMIN_PASSWORD_EMPTY",
                "未配置管理员口令",
            ));
        }
        let mut response = self
            .http
            .get(self.url(path))
            .header("x-admin-auth", admin.trim())
            .send()
            .await
            .map_err(|_| {
                network_error("TEMPMAIL_GLOBAL_HTTP_FAILED", "全局收件箱请求失败", true)
            })?;
        let status = response.status();
        if legacy && matches!(status.as_u16(), 404 | 405 | 501) {
            return Ok(None);
        }
        if matches!(status.as_u16(), 401 | 403) {
            return Err(AppError::Auth {
                code: "TEMPMAIL_GLOBAL_AUTH_FAILED".to_owned(),
                message: "管理员认证被拒绝".to_owned(),
                retryable: false,
            });
        }
        if !status.is_success() {
            return Err(network_error(
                "TEMPMAIL_GLOBAL_HTTP_STATUS_FAILED",
                format!("全局收件箱返回 HTTP {}", status.as_u16()),
                status.is_server_error(),
            ));
        }
        if response
            .content_length()
            .is_some_and(|length| length > RESPONSE_LIMIT as u64)
        {
            return Err(over_limit());
        }
        let mut bytes = Vec::new();
        while let Some(chunk) = response.chunk().await.map_err(|_| {
            network_error(
                "TEMPMAIL_GLOBAL_BODY_READ_FAILED",
                "全局收件箱响应未完整读取",
                true,
            )
        })? {
            if chunk.len() > RESPONSE_LIMIT.saturating_sub(bytes.len()) {
                return Err(over_limit());
            }
            bytes.extend_from_slice(&chunk);
        }
        serde_json::from_slice(&bytes)
            .map(Some)
            .map_err(|_| invalid())
    }
}

fn validate_mail(item: &serde_json::Value) -> AppResult<()> {
    if item
        .get("id")
        .and_then(serde_json::Value::as_i64)
        .is_none_or(|id| id <= 0)
        || !item
            .get("address")
            .and_then(serde_json::Value::as_str)
            .is_some_and(|address| !address.is_empty() && address.len() <= 512)
        || !item.get("raw").is_some_and(serde_json::Value::is_string)
    {
        return Err(invalid());
    }
    Ok(())
}

use super::*;

/// JMAP 低层 HTTP 客户端。
#[derive(Debug, Clone)]
pub struct JmapClient {
    pub(crate) config: JmapConnectionConfig,
    pub(crate) http: Client,
}

impl JmapClient {
    /// 由应用的 IMAP/JMAP 账户通用远端设置创建 JMAP 客户端。
    ///
    /// # Errors
    ///
    /// URL 或代理无效时返回错误。
    pub fn from_endpoint(
        account_id: AccountId,
        host: &str,
        port: u16,
        jmap_account_id: String,
        proxy_url: Option<&str>,
    ) -> AppResult<Self> {
        let host = host.trim();
        let api_url = if host.starts_with("http://") || host.starts_with("https://") {
            host.to_owned()
        } else {
            let port = if port == 0 { 443 } else { port };
            format!("https://{host}:{port}/jmap/api/")
        };
        Self::with_proxy(
            JmapConnectionConfig {
                account_id,
                api_url,
                jmap_account_id,
                timeout: Duration::from_secs(30),
            },
            proxy_url,
        )
    }

    /// 创建 JMAP 客户端。
    ///
    /// # Errors
    ///
    /// 当 URL 或 HTTP client 配置无效时返回错误。
    pub fn new(config: JmapConnectionConfig) -> AppResult<Self> {
        parse_api_url(&config.api_url)?;
        let http = Client::builder()
            .timeout(config.timeout)
            .build()
            .map_err(|error| network_error("JMAP_HTTP_CLIENT_FAILED", error.to_string(), false))?;
        Ok(Self { config, http })
    }

    /// 创建支持可选代理 URL 的 JMAP 客户端。
    ///
    /// # Errors
    ///
    /// 当 URL 或代理 HTTP 客户端配置无效时返回错误。
    pub fn with_proxy(config: JmapConnectionConfig, proxy_url: Option<&str>) -> AppResult<Self> {
        parse_api_url(&config.api_url)?;
        let http = crate::proxied_http_client(proxy_url)?;
        Ok(Self { config, http })
    }

    /// 创建仅用于测试或已知有效配置的客户端。
    ///
    /// # Panics
    ///
    /// 当配置无效时 panic。
    #[must_use]
    pub fn new_unchecked(config: JmapConnectionConfig) -> Self {
        Self::new(config).expect("jmap config must be valid")
    }

    /// 获取全部 mailbox。
    ///
    /// # Errors
    ///
    /// 当 HTTP、鉴权或 JMAP 响应解析失败时返回错误。
    pub async fn list_mailboxes(&self, auth: &JmapAuth<'_>) -> AppResult<Vec<JmapMailbox>> {
        let request = jmap_request(vec![method_call(
            "Mailbox/get",
            json!({
                "accountId": self.config.jmap_account_id,
                "ids": null,
                "properties": ["id", "name", "parentId", "role", "sortOrder"]
            }),
            "mailboxes",
        )]);
        let response = self.post(auth, &request).await?;
        parse_mailbox_get_response(&response)
    }

    /// 查询 mailbox 内的 email id。
    ///
    /// # Errors
    ///
    /// 当 HTTP、鉴权或 JMAP 响应解析失败时返回错误。
    pub async fn query_email_ids(
        &self,
        auth: &JmapAuth<'_>,
        mailbox_id: &str,
        position: u32,
        limit: u32,
    ) -> AppResult<Vec<String>> {
        let request = jmap_request(vec![method_call(
            "Email/query",
            json!({
                "accountId": self.config.jmap_account_id,
                "filter": { "inMailbox": mailbox_id },
                "sort": [{ "property": "receivedAt", "isAscending": false }],
                "position": position,
                "limit": limit
            }),
            "email-query",
        )]);
        let response = self.post(auth, &request).await?;
        parse_email_query_response(&response)
    }

    /// 批量获取 email 元数据。
    ///
    /// # Errors
    ///
    /// 当 HTTP、鉴权或 JMAP 响应解析失败时返回错误。
    pub async fn get_emails(
        &self,
        auth: &JmapAuth<'_>,
        ids: &[String],
    ) -> AppResult<Vec<JmapEmail>> {
        let request = jmap_request(vec![method_call(
            "Email/get",
            json!({
                "accountId": self.config.jmap_account_id,
                "ids": ids,
                "properties": [
                    "id",
                    "mailboxIds",
                    "keywords",
                    "from",
                    "subject",
                    "preview",
                    "hasAttachment", "messageId", "inReplyTo", "references", "receivedAt", "sentAt"
                ]
            }),
            "email-get",
        )]);
        let response = self.post(auth, &request).await?;
        let (_, result) = first_method_response(&response, "Email/get", "email-get")?;
        let not_found = result.get("notFound").and_then(Value::as_array);
        let emails = parse_email_get_response(&response)?;
        if ids.iter().any(|id| {
            !emails.iter().any(|email| &email.id == id)
                && !not_found
                    .is_some_and(|missing| missing.iter().any(|value| value.as_str() == Some(id)))
        }) {
            return Err(protocol_error(
                "JMAP_EMAIL_GET_INCOMPLETE",
                "JMAP Email/get 未返回请求对象或明确的未找到结果",
            ));
        }
        Ok(emails)
    }

    /// 读取账户级引导快照的一页 Email/query 及该查询顺序对应的 state。
    ///
    /// # Errors
    ///
    /// HTTP、协议错误或缺少查询状态时返回错误。
    pub async fn query_account_email_page(
        &self,
        auth: &JmapAuth<'_>,
        position: u32,
        limit: u32,
    ) -> AppResult<(String, Vec<String>)> {
        let request = jmap_request(vec![method_call(
            "Email/query",
            json!({
                "accountId": self.config.jmap_account_id,
                "sort": [{ "property": "receivedAt", "isAscending": false }],
                "position": position,
                "limit": limit,
            }),
            "email-query",
        )]);
        let response = self.post(auth, &request).await?;
        let (_, page) = first_method_response(&response, "Email/query", "email-query")?;
        Ok((
            required_string(page, "queryState", "JMAP_EMAIL_QUERY_INVALID")?,
            string_array(page, "ids", "JMAP_EMAIL_QUERY_INVALID")?,
        ))
    }

    /// 获取当前 `Email` 对象集合的 state 字符串。
    ///
    /// 通过 `Email/get` 传入空 `ids` 列表，仅取回响应中的 `state`，
    /// 供初次同步后持久化为增量游标。
    ///
    /// # Errors
    ///
    /// 当 HTTP、鉴权或 JMAP 响应解析失败时返回错误。
    pub async fn email_state(&self, auth: &JmapAuth<'_>) -> AppResult<String> {
        let request = jmap_request(vec![method_call(
            "Email/get",
            json!({
                "accountId": self.config.jmap_account_id,
                "ids": []
            }),
            "email-state",
        )]);
        let response = self.post(auth, &request).await?;
        parse_state_response(&response, "Email/get", "email-state")
    }

    /// 获取 Email 对象增量。
    ///
    /// # Errors
    ///
    /// 当 HTTP、鉴权或 JMAP 响应解析失败时返回错误。
    pub async fn email_changes(
        &self,
        auth: &JmapAuth<'_>,
        since_state: &str,
    ) -> AppResult<JmapChanges> {
        self.changes(auth, "Email/changes", since_state, "email-changes")
            .await
    }

    /// 获取 Mailbox 对象增量。
    ///
    /// # Errors
    ///
    /// 当 HTTP、鉴权或 JMAP 响应解析失败时返回错误。
    pub async fn mailbox_changes(
        &self,
        auth: &JmapAuth<'_>,
        since_state: &str,
    ) -> AppResult<JmapChanges> {
        self.changes(auth, "Mailbox/changes", since_state, "mailbox-changes")
            .await
    }

    /// `Email/set` 更新邮件 keywords（标志写回）。
    ///
    /// # Errors
    ///
    /// 当 HTTP、鉴权或 set 被拒时返回错误。
    pub async fn set_email_keywords(
        &self,
        auth: &JmapAuth<'_>,
        email_id: &str,
        add: &[&str],
        remove: &[&str],
    ) -> AppResult<()> {
        let request =
            build_email_set_keywords_request(&self.config.jmap_account_id, email_id, add, remove);
        let response = self.post(auth, &request).await?;
        parse_email_set_response(&response, "email-set", email_id)
    }

    /// `Email/set` 移动邮件到目标 mailbox（标志/移动写回）。
    ///
    /// # Errors
    ///
    /// 当 HTTP、鉴权或 set 被拒时返回错误。
    pub async fn move_email(
        &self,
        auth: &JmapAuth<'_>,
        email_id: &str,
        mailbox_id: &str,
    ) -> AppResult<()> {
        let request =
            build_email_set_mailbox_request(&self.config.jmap_account_id, email_id, mailbox_id);
        let response = self.post(auth, &request).await?;
        parse_email_set_response(&response, "email-set", email_id)
    }

    /// `EmailSubmission/set` 发送已存在的草稿邮件。
    ///
    /// # Errors
    ///
    /// 当 HTTP、鉴权或提交被拒时返回错误。
    pub async fn submit_email(
        &self,
        auth: &JmapAuth<'_>,
        identity_id: &str,
        email_id: &str,
    ) -> AppResult<()> {
        let request =
            build_email_submission_request(&self.config.jmap_account_id, identity_id, email_id);
        let response = self.post(auth, &request).await?;
        parse_email_set_response(&response, "email-submission", "submission")
    }

    pub(crate) async fn changes(
        &self,
        auth: &JmapAuth<'_>,
        method: &str,
        since_state: &str,
        call_id: &str,
    ) -> AppResult<JmapChanges> {
        let request = jmap_request(vec![method_call(
            method,
            json!({
                "accountId": self.config.jmap_account_id,
                "sinceState": since_state,
                "maxChanges": 50,
            }),
            call_id,
        )]);
        let response = self.post(auth, &request).await?;
        parse_changes_response(&response, call_id)
    }

    pub(crate) async fn post(
        &self,
        auth: &JmapAuth<'_>,
        request: &JmapRequest,
    ) -> AppResult<Value> {
        if auth.access_token.trim().is_empty() {
            return Err(auth_error(
                "JMAP_ACCESS_TOKEN_EMPTY",
                "jmap access token must not be empty",
            ));
        }
        let body = serde_json::to_vec(request)
            .map_err(|error| protocol_error("JMAP_REQUEST_JSON_INVALID", error.to_string()))?;
        let response = self
            .http
            .post(parse_api_url(&self.config.api_url)?)
            .bearer_auth(auth.access_token)
            .header("content-type", "application/json")
            .body(body)
            .send()
            .await
            .map_err(|error| network_error("JMAP_HTTP_FAILED", error.to_string(), true))?;
        let status = response.status();
        let body = response
            .text()
            .await
            .map_err(|error| network_error("JMAP_BODY_READ_FAILED", error.to_string(), true))?;
        if status == StatusCode::UNAUTHORIZED || status == StatusCode::FORBIDDEN {
            return Err(auth_error("JMAP_AUTH_FAILED", body));
        }
        if !status.is_success() {
            return Err(network_error(
                "JMAP_HTTP_STATUS_FAILED",
                format!("jmap endpoint returned HTTP {status}: {body}"),
                status.is_server_error(),
            ));
        }
        serde_json::from_str(&body).map_err(|error| {
            protocol_error("JMAP_RESPONSE_JSON_INVALID", format!("{error}: {body}"))
        })
    }

    /// 拉取 JMAP 账户邮箱列表、对应最近信封批与当前 `email_state`。
    ///
    /// # Errors
    ///
    /// 当 JMAP 请求、解析或代理初始化失败时返回错误。
    #[allow(clippy::type_complexity, clippy::too_many_arguments)]
    pub async fn fetch_sync_snapshot(
        account_id: AccountId,
        host: &str,
        port: u16,
        jmap_account_id: String,
        access_token: &str,
        proxy_url: Option<&str>,
        folder_filter: Option<FolderId>,
        limit: u32,
    ) -> AppResult<(
        String,
        Vec<Folder>,
        Vec<(
            Folder,
            Vec<(MessageEnvelope, mailbox_core::JmapMessageMapping)>,
        )>,
    )> {
        let trimmed = host.trim();
        let api_url = if trimmed.starts_with("http://") || trimmed.starts_with("https://") {
            trimmed.to_owned()
        } else {
            let eff_port = if port == 0 { 443 } else { port };
            format!("https://{trimmed}:{eff_port}/jmap/api/")
        };
        let client = Self::with_proxy(
            JmapConnectionConfig {
                account_id,
                api_url,
                jmap_account_id,
                timeout: Duration::from_secs(30),
            },
            proxy_url,
        )?;
        let auth = JmapAuth { access_token };
        let mailboxes = client.list_mailboxes(&auth).await?;
        let folders: Vec<_> = mailboxes
            .iter()
            .map(|mb| jmap_mailbox_to_folder(account_id, mb))
            .collect();
        let email_state = client.email_state(&auth).await?;
        let mut batches = Vec::new();
        for mb in mailboxes {
            let folder = jmap_mailbox_to_folder(account_id, &mb);
            if folder_filter.is_some_and(|id| folder.id != id) {
                continue;
            }
            let ids = client.query_email_ids(&auth, &mb.id, 0, limit).await?;
            let emails = if ids.is_empty() {
                Vec::new()
            } else {
                client.get_emails(&auth, &ids).await?
            };
            let rows = emails
                .into_iter()
                .map(|email| {
                    let message_id = jmap_message_id(account_id, &email.id);
                    let mapping = mailbox_core::JmapMessageMapping {
                        account_id,
                        folder_id: folder.id,
                        message_id,
                        email_id: email.id.clone(),
                    };
                    (
                        jmap_email_to_envelope(account_id, folder.id, &email),
                        mapping,
                    )
                })
                .collect();
            batches.push((folder, rows));
        }
        Ok((email_state, folders, batches))
    }
}

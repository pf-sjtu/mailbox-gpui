use super::*;

const MAX_MIME_BYTES: usize = 64 * 1024 * 1024;

impl JmapClient {
    /// 从 JMAP 下载端点读取原始 MIME，供正文与附件沿用原有解析器。
    ///
    /// # Errors
    ///
    /// 对象不存在、会话或下载端点无效、鉴权失败或超过本地大小限制时返回错误。
    pub async fn download_email_mime(
        &self,
        auth: &JmapAuth<'_>,
        email_id: &str,
    ) -> AppResult<Vec<u8>> {
        let request = jmap_request(vec![method_call(
            "Email/get",
            json!({
                "accountId": self.config.jmap_account_id,
                "ids": [email_id],
                "properties": ["id", "blobId"]
            }),
            "email-blob",
        )]);
        let response = self.post(auth, &request).await?;
        let (_, result) = first_method_response(&response, "Email/get", "email-blob")?;
        let item = result["list"]
            .as_array()
            .and_then(|items| {
                items
                    .iter()
                    .find(|item| item["id"].as_str() == Some(email_id))
            })
            .ok_or_else(|| AppError::NotFound {
                code: "JMAP_EMAIL_MISSING".to_owned(),
                message: "JMAP 邮件已不在服务器".to_owned(),
            })?;
        let blob_id = required_string(item, "blobId", "JMAP_EMAIL_BLOB_MISSING")?;
        let api = parse_api_url(&self.config.api_url)?;
        let session_url = api
            .join("/.well-known/jmap")
            .map_err(|error| protocol_error("JMAP_SESSION_URL_INVALID", error.to_string()))?;
        let session: Value = checked_get(self, auth, session_url)
            .await?
            .json()
            .await
            .map_err(|error| protocol_error("JMAP_SESSION_INVALID", error.to_string()))?;
        let template = required_string(&session, "downloadUrl", "JMAP_DOWNLOAD_URL_MISSING")?;
        let download_url =
            mime_download_url(&api, &template, &self.config.jmap_account_id, &blob_id)?;
        let mut response = checked_get(self, auth, download_url).await?;
        if response
            .content_length()
            .is_some_and(|size| size > MAX_MIME_BYTES as u64)
        {
            return Err(protocol_error(
                "JMAP_MIME_TOO_LARGE",
                "JMAP 邮件超过 64 MiB 下载限制",
            ));
        }
        let mut body = Vec::new();
        while let Some(chunk) = response
            .chunk()
            .await
            .map_err(|error| network_error("JMAP_DOWNLOAD_READ_FAILED", error.to_string(), true))?
        {
            if body.len().saturating_add(chunk.len()) > MAX_MIME_BYTES {
                return Err(protocol_error(
                    "JMAP_MIME_TOO_LARGE",
                    "JMAP 邮件超过 64 MiB 下载限制",
                ));
            }
            body.extend_from_slice(&chunk);
        }
        Ok(body)
    }
}

async fn checked_get(
    client: &JmapClient,
    auth: &JmapAuth<'_>,
    url: Url,
) -> AppResult<reqwest::Response> {
    let response = client
        .http
        .get(url)
        .bearer_auth(auth.access_token)
        .send()
        .await
        .map_err(|error| {
            network_error(
                "JMAP_DOWNLOAD_FAILED",
                error.without_url().to_string(),
                true,
            )
        })?;
    let status = response.status();
    if matches!(status, StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN) {
        return Err(auth_error("JMAP_AUTH_FAILED", format!("HTTP {status}")));
    }
    if !status.is_success() {
        return Err(network_error(
            "JMAP_DOWNLOAD_FAILED",
            format!("HTTP {status}"),
            status.is_server_error(),
        ));
    }
    Ok(response)
}

fn mime_download_url(api: &Url, template: &str, account_id: &str, blob_id: &str) -> AppResult<Url> {
    let template = template
        .replace("{accountId}", &urlencoding::encode(account_id))
        .replace("{blobId}", &urlencoding::encode(blob_id))
        .replace("{name}", "message.eml")
        .replace("{type}", "message%2Frfc822");
    let url = api
        .join(&template)
        .map_err(|error| protocol_error("JMAP_DOWNLOAD_URL_INVALID", error.to_string()))?;
    if url.origin() != api.origin() || !url.username().is_empty() || url.password().is_some() {
        return Err(protocol_error(
            "JMAP_DOWNLOAD_ORIGIN_MISMATCH",
            "JMAP 下载地址与已配置端点不同源",
        ));
    }
    Ok(url)
}

#[test]
fn expands_mime_download_template_without_forwarding_token_to_other_origins() {
    let api = Url::parse("https://jmap.example.test/api").unwrap();
    let template = "/download/{accountId}/{blobId}/{name}?type={type}";
    let url = mime_download_url(&api, template, "a/b", "b?2").unwrap();
    assert_eq!(
        url.as_str(),
        "https://jmap.example.test/download/a%2Fb/b%3F2/message.eml?type=message%2Frfc822"
    );
    assert!(mime_download_url(&api, "https://other.example.test/{blobId}", "a", "b").is_err());
}

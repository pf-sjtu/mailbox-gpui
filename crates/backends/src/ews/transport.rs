use super::*;

impl EwsClient {
    pub(super) async fn post_soap_write(&self, auth: &EwsAuth, body: &str) -> AppResult<String> {
        let result = match auth {
            EwsAuth::Basic { username, password } => {
                match self.post_soap_ntlm(username, password, body, None).await {
                    Err(AppError::Auth { .. }) => {
                        self.post_soap_basic(username, password, body, None).await
                    }
                    other => other,
                }
            }
            EwsAuth::Bearer { .. } => self.post_soap(auth, body).await,
        };
        result.map_err(|error| match error {
            AppError::Network { .. } => AppError::Network {
                code: "EWS_WRITE_OUTCOME_UNKNOWN".to_owned(),
                message: error.to_string(),
                retryable: false,
            },
            other => other,
        })
    }

    /// 发送一个 SOAP 请求并返回响应 XML 文本。
    ///
    /// 密码账户优先 NTLM（IIS/Exchange on-prem 常不接受 Basic），失败再回退 Basic。
    ///
    /// # Errors
    ///
    /// 当网络、鉴权或服务端返回非 2xx 时返回错误。
    pub async fn post_soap(&self, auth: &EwsAuth, body: &str) -> AppResult<String> {
        self.post_soap_inner(auth, body, None).await
    }

    pub(super) async fn post_soap_inner(
        &self,
        auth: &EwsAuth,
        body: &str,
        limit: Option<usize>,
    ) -> AppResult<String> {
        match auth {
            EwsAuth::Basic { username, password } => {
                match self.post_soap_ntlm(username, password, body, limit).await {
                    Ok(text) => Ok(text),
                    Err(ntlm_err) => {
                        // NTLM 失败再试 Basic（少数网关只开 Basic）
                        match self.post_soap_basic(username, password, body, limit).await {
                            Ok(text) => Ok(text),
                            Err(basic_err) => {
                                // 优先返回更具体的 NTLM/鉴权错误
                                if matches!(ntlm_err, AppError::Auth { .. }) {
                                    Err(ntlm_err)
                                } else {
                                    Err(basic_err)
                                }
                            }
                        }
                    }
                }
            }
            EwsAuth::Bearer { access_token } => {
                let response = self
                    .http
                    .post(&self.config.endpoint)
                    .header("content-type", "text/xml; charset=utf-8")
                    .bearer_auth(access_token)
                    .body(body.to_owned())
                    .send()
                    .await
                    .map_err(|error| network_error("EWS_HTTP_FAILED", error.to_string()))?;
                Self::response_text(response, limit).await
            }
        }
    }

    pub(crate) async fn post_soap_basic(
        &self,
        username: &str,
        password: &str,
        body: &str,
        limit: Option<usize>,
    ) -> AppResult<String> {
        let response = self
            .http
            .post(&self.config.endpoint)
            .header("content-type", "text/xml; charset=utf-8")
            .basic_auth(username, Some(password))
            .body(body.to_owned())
            .send()
            .await
            .map_err(|error| network_error("EWS_HTTP_FAILED", error.to_string()))?;
        Self::response_text(response, limit).await
    }

    /// `NTLMv2` 两阶段握手后发送 SOAP（对齐 requests-ntlm / 雷鸟 on-prem 习惯）。
    pub(crate) async fn post_soap_ntlm(
        &self,
        username: &str,
        password: &str,
        body: &str,
        limit: Option<usize>,
    ) -> AppResult<String> {
        let (domain, user) = split_ntlm_identity(username);
        let workstation = "MAILBOX".to_owned();
        let nego_flags = ntlmclient::Flags::NEGOTIATE_UNICODE
            | ntlmclient::Flags::REQUEST_TARGET
            | ntlmclient::Flags::NEGOTIATE_NTLM
            | ntlmclient::Flags::NEGOTIATE_WORKSTATION_SUPPLIED;
        let nego_msg = ntlmclient::Message::Negotiate(ntlmclient::NegotiateMessage {
            flags: nego_flags,
            supplied_domain: String::new(),
            supplied_workstation: workstation.clone(),
            os_version: ntlmclient::OsVersion::default(),
        });
        let nego_bytes = nego_msg
            .to_bytes()
            .map_err(|error| network_error("EWS_NTLM_ENCODE_FAILED", error.to_string()))?;
        let nego_b64 = BASE64.encode(&nego_bytes);
        let nego_header = format!("NTLM {nego_b64}");

        // Type1：触发 401 + Type2 challenge。IIS 要求 Content-Length（空 body 也要 0）。
        let challenge_resp = self
            .http
            .post(&self.config.endpoint)
            .header("content-type", "text/xml; charset=utf-8")
            .header(
                AUTHORIZATION,
                HeaderValue::from_str(&nego_header)
                    .map_err(|error| network_error("EWS_NTLM_HEADER_INVALID", error.to_string()))?,
            )
            .header("content-length", "0")
            .body("")
            .send()
            .await
            .map_err(|error| network_error("EWS_NTLM_NEGOTIATE_FAILED", error.to_string()))?;

        let challenge_b64 = extract_ntlm_challenge(
            challenge_resp.headers().get_all(WWW_AUTHENTICATE),
        )
        .ok_or_else(|| AppError::Auth {
            code: "EWS_NTLM_CHALLENGE_MISSING".to_owned(),
            message: format!(
                "EWS NTLM challenge missing (HTTP {}); server may not offer NTLM",
                challenge_resp.status()
            ),
            retryable: false,
        })?;
        let challenge_bytes = BASE64
            .decode(challenge_b64.as_bytes())
            .map_err(|error| network_error("EWS_NTLM_CHALLENGE_B64", error.to_string()))?;
        let challenge = ntlmclient::Message::try_from(challenge_bytes.as_slice())
            .map_err(|error| network_error("EWS_NTLM_CHALLENGE_PARSE", format!("{error:?}")))?;
        let challenge_content = match challenge {
            ntlmclient::Message::Challenge(c) => c,
            other => {
                return Err(network_error(
                    "EWS_NTLM_UNEXPECTED_MESSAGE",
                    format!("expected Challenge, got {other:?}"),
                ));
            }
        };
        let target_info_bytes: Vec<u8> = challenge_content
            .target_information
            .iter()
            .flat_map(ntlmclient::TargetInfoEntry::to_bytes)
            .collect();
        let creds = ntlmclient::Credentials {
            username: user,
            password: password.to_owned(),
            domain,
        };
        let challenge_response = ntlmclient::respond_challenge_ntlm_v2(
            challenge_content.challenge,
            &target_info_bytes,
            ntlmclient::get_ntlm_time(),
            &creds,
        );
        let auth_flags = ntlmclient::Flags::NEGOTIATE_UNICODE | ntlmclient::Flags::NEGOTIATE_NTLM;
        let auth_msg = challenge_response.to_message(&creds, &workstation, auth_flags);
        let auth_bytes = auth_msg
            .to_bytes()
            .map_err(|error| network_error("EWS_NTLM_AUTH_ENCODE_FAILED", error.to_string()))?;
        let auth_header = format!("NTLM {}", BASE64.encode(&auth_bytes));

        // Type3 + 真实 SOAP body
        let response = self
            .http
            .post(&self.config.endpoint)
            .header("content-type", "text/xml; charset=utf-8")
            .header(
                AUTHORIZATION,
                HeaderValue::from_str(&auth_header)
                    .map_err(|error| network_error("EWS_NTLM_HEADER_INVALID", error.to_string()))?,
            )
            .body(body.to_owned())
            .send()
            .await
            .map_err(|error| network_error("EWS_HTTP_FAILED", error.to_string()))?;
        Self::response_text(response, limit).await
    }

    async fn response_text(response: reqwest::Response, limit: Option<usize>) -> AppResult<String> {
        let status = response.status();
        let text = response_text(response, limit).await?;
        if status == StatusCode::UNAUTHORIZED || status == StatusCode::FORBIDDEN {
            return Err(AppError::Auth {
                code: "EWS_AUTH_FAILED".to_owned(),
                message: if text.trim().is_empty() {
                    format!("EWS authentication failed (HTTP {status})")
                } else {
                    text
                },
                retryable: false,
            });
        }
        if !status.is_success() {
            return Err(network_error(
                "EWS_HTTP_STATUS_FAILED",
                format!("ews endpoint returned HTTP {status}: {text}"),
            ));
        }
        Ok(text)
    }
}

async fn response_text(mut response: reqwest::Response, limit: Option<usize>) -> AppResult<String> {
    let too_large = || network_error("EWS_RESPONSE_TOO_LARGE", "Exchange MIME 响应超过读取上限");
    if let Some(limit) = limit
        && response
            .content_length()
            .is_some_and(|length| length > limit as u64)
    {
        return Err(too_large());
    }
    let content_type = response
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .map(str::to_owned);
    let mut bytes = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|error| network_error("EWS_BODY_READ_FAILED", error.to_string()))?
    {
        if limit.is_some_and(|limit| chunk.len() > limit - bytes.len()) {
            return Err(too_large());
        }
        bytes.extend_from_slice(&chunk);
    }
    Ok(decode_soap_response(bytes, content_type.as_deref()))
}

fn decode_soap_response(mut bytes: Vec<u8>, content_type: Option<&str>) -> String {
    use encoding_rs::{Encoding, UTF_8};
    use quick_xml::{events::Event, reader::Reader};

    let bom = Encoding::for_bom(&bytes).map(|(encoding, offset)| {
        bytes.drain(..offset);
        encoding
    });
    let transport = content_type.and_then(|value| {
        value.split(';').skip(1).find_map(|parameter| {
            let (name, label) = parameter.split_once('=')?;
            if name.trim().eq_ignore_ascii_case("charset") {
                Encoding::for_label(label.trim().trim_matches(['\'', '"']).as_bytes())
            } else {
                None
            }
        })
    });
    let declaration = |bytes: &[u8]| match Reader::from_reader(bytes).read_event() {
        Ok(Event::Decl(decl)) => decl
            .encoding()?
            .ok()
            .and_then(|label| Encoding::for_label(&label)),
        _ => None,
    };
    let encoding = bom
        .or(transport)
        .or_else(|| declaration(&bytes))
        .unwrap_or(UTF_8);
    if encoding == UTF_8 {
        return match String::from_utf8(bytes) {
            Ok(text) => text,
            Err(error) => declaration(error.as_bytes())
                .unwrap_or(UTF_8)
                .decode_without_bom_handling(error.as_bytes())
                .0
                .into_owned(),
        };
    }
    encoding.decode_without_bom_handling(&bytes).0.into_owned()
}

#[cfg(test)]
mod charset_tests {
    use super::*;

    #[test]
    fn soap_charset_keeps_body_and_preview_chinese() {
        for label in ["gb2312", "gbk", "gb18030"] {
            let mut bytes = format!(
                "<?xml version='1.0' encoding='{label}'?><Envelope><Message><ItemId Id='fixture'/>\
                 <Preview>[cid:logo.png] "
            )
            .into_bytes();
            bytes.extend_from_slice(b"\xd6\xd0\xce\xc4</Preview><Body BodyType='HTML'>&lt;p&gt;\xd6\xd0\xce\xc4&lt;/p&gt;</Body></Message></Envelope>");
            let xml = decode_soap_response(bytes, None);
            let item = parse_items_response(&xml).unwrap().remove(0);
            assert_eq!(item.preview.as_deref(), Some("[cid:logo.png] 中文"));
            assert_eq!(
                parse_get_item_body(&xml).unwrap().html.as_deref(),
                Some("<p>中文</p>")
            );
        }
    }
}

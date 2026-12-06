use super::*;
use quick_xml::{events::Event, reader::Reader};

impl EwsClient {
    /// 按 `ItemId` 获取 Exchange 导出的 MIME，保留内嵌图片和文件部件。
    ///
    /// # Errors
    /// 网络请求失败、服务器未返回 MIME 或 Base64 无效时返回错误。
    pub async fn get_item_mime(&self, auth: &EwsAuth, item_id: &str) -> AppResult<Vec<u8>> {
        let body = format!(
            "<m:GetItem><m:ItemShape><t:BaseShape>IdOnly</t:BaseShape>\
             <t:IncludeMimeContent>true</t:IncludeMimeContent></m:ItemShape>\
             <m:ItemIds><t:ItemId Id=\"{}\"/></m:ItemIds></m:GetItem>",
            xml_escape(item_id),
        );
        let request = soap_envelope(&self.config.server_version, &body);
        // MIME 内容经过 Base64 包装。
        let response = self
            .post_soap_inner(auth, &request, Some(128 * 1024 * 1024))
            .await?;
        require_ews_success(&response, "EWS_MIME_REQUEST_FAILED")?;
        let mut reader = Reader::from_str(&response);
        loop {
            match reader
                .read_event()
                .map_err(|error| parse_error(error.to_string()))?
            {
                Event::Start(tag) if local_name(tag.name().as_ref()) == "MimeContent" => {
                    let text = reader
                        .read_text(tag.name())
                        .map_err(|error| parse_error(error.to_string()))?;
                    let text = text.trim_ascii();
                    let mut compact = Vec::new();
                    let encoded = if text.iter().any(u8::is_ascii_whitespace) {
                        compact.extend(
                            text.iter()
                                .copied()
                                .filter(|byte| !byte.is_ascii_whitespace()),
                        );
                        compact.as_slice()
                    } else {
                        text
                    };
                    if !encoded.is_empty() {
                        return BASE64
                            .decode(encoded)
                            .map_err(|error| parse_error(error.to_string()));
                    }
                    break;
                }
                Event::Eof => break,
                _ => {}
            }
        }
        Err(network_error(
            "EWS_MIME_MISSING",
            "Exchange 未返回邮件 MIME",
        ))
    }
}

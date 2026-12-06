use super::{AppError, AppResult, EwsAuth, EwsClient, parse_error};
use quick_xml::{events::Event, reader::Reader};
use std::sync::atomic::{AtomicBool, Ordering};

pub(super) const PREVIEW_FIELD: &str = r#"<t:FieldURI FieldURI="item:Preview"/>"#;
pub(super) const PREVIEW_PROPERTY: &str =
    r#"<t:AdditionalProperties><t:FieldURI FieldURI="item:Preview"/></t:AdditionalProperties>"#;

#[derive(Debug, Default)]
pub(super) struct PreviewSupport {
    pub(super) find_rejected: AtomicBool,
    pub(super) sync_rejected: AtomicBool,
}

impl EwsClient {
    pub(super) async fn post_with_preview_fallback(
        &self,
        auth: &EwsAuth,
        request: &str,
        rejected: &AtomicBool,
    ) -> AppResult<String> {
        if rejected.load(Ordering::Relaxed) {
            return self
                .post_soap(
                    auth,
                    &request
                        .replace(PREVIEW_PROPERTY, "")
                        .replace(PREVIEW_FIELD, ""),
                )
                .await;
        }
        let result = self.post_soap(auth, request).await;
        let rejection = match &result {
            Ok(xml) => rejects_preview(xml),
            Err(AppError::Network { code, message, .. }) if code == "EWS_HTTP_STATUS_FAILED" => {
                message
                    .find('<')
                    .is_some_and(|index| rejects_preview(&message[index..]))
            }
            _ => false,
        };
        if rejection {
            rejected.store(true, Ordering::Relaxed);
            return self
                .post_soap(
                    auth,
                    &request
                        .replace(PREVIEW_PROPERTY, "")
                        .replace(PREVIEW_FIELD, ""),
                )
                .await;
        }
        result
    }
}

fn rejects_preview(xml: &str) -> bool {
    let mut reader = Reader::from_str(xml);
    while let Ok(event) = reader.read_event() {
        match event {
            Event::Start(tag) if tag.local_name().as_ref() == b"ResponseCode" => {
                let Ok(code) = reader.read_text(tag.name()) else {
                    continue;
                };
                let Ok(code) = code.xml10_content() else {
                    continue;
                };
                let code = code.trim();
                if matches!(
                    code,
                    "ErrorInvalidPropertyRequest"
                        | "ErrorInvalidPropertyForOperation"
                        | "ErrorInvalidPropertyVersion"
                        | "ErrorInvalidPropertySet"
                        | "ErrorUnsupportedPathForQuery"
                ) || (code == "ErrorSchemaValidation" && xml.contains("item:Preview"))
                {
                    return true;
                }
            }
            Event::Eof => break,
            _ => {}
        }
    }
    false
}

pub(super) fn decode_preview(xml: &str) -> AppResult<Option<String>> {
    let mut reader = Reader::from_str(xml);
    let mut preview = String::new();
    loop {
        match reader
            .read_event()
            .map_err(|error| parse_error(error.to_string()))?
        {
            Event::Text(text) => preview.push_str(
                &text
                    .xml10_content()
                    .map_err(|error| parse_error(error.to_string()))?,
            ),
            Event::CData(text) => preview.push_str(
                &text
                    .xml10_content()
                    .map_err(|error| parse_error(error.to_string()))?,
            ),
            Event::GeneralRef(entity) => {
                let name = entity
                    .decode()
                    .map_err(|error| parse_error(error.to_string()))?;
                let raw = format!("&{name};");
                preview.push_str(
                    &quick_xml::escape::unescape(&raw)
                        .map_err(|error| parse_error(error.to_string()))?,
                );
            }
            Event::Eof => break,
            _ => {}
        }
    }
    let preview = preview.trim();
    Ok((!preview.is_empty()).then(|| preview.to_owned()))
}

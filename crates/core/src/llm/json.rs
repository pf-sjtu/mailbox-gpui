use super::*;

/// 从任意文本中抽取第一个 JSON 对象（支持 fenced `json` 代码块）。
///
/// # Errors
///
/// 当找不到可解析对象时返回错误。
pub fn extract_json_object_from_text(text: &str) -> AppResult<String> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Err(AppError::validation(
            "LLM_JSON_EMPTY",
            "empty structured content",
        ));
    }
    // 直接整体解析
    if let Ok(value) = serde_json::from_str::<Value>(trimmed)
        && value.is_object()
    {
        return Ok(trimmed.to_owned());
    }
    // ```json ... ```
    if let Some(start) = trimmed.find("```") {
        let after = &trimmed[start + 3..];
        let after = after
            .strip_prefix("json")
            .or_else(|| after.strip_prefix("JSON"))
            .unwrap_or(after);
        let after = after.trim_start_matches(['\r', '\n', ' ']);
        if let Some(end) = after.find("```") {
            let block = after[..end].trim();
            if let Ok(value) = serde_json::from_str::<Value>(block)
                && value.is_object()
            {
                return Ok(block.to_owned());
            }
        }
    }
    // 括号匹配
    if let Some(start) = trimmed.find('{') {
        let bytes = trimmed.as_bytes();
        let mut depth = 0i32;
        let mut in_str = false;
        let mut escape = false;
        for (i, &b) in bytes.iter().enumerate().skip(start) {
            let c = b as char;
            if in_str {
                if escape {
                    escape = false;
                } else if c == '\\' {
                    escape = true;
                } else if c == '"' {
                    in_str = false;
                }
                continue;
            }
            match c {
                '"' => in_str = true,
                '{' => depth += 1,
                '}' => {
                    depth -= 1;
                    if depth == 0 {
                        let slice = &trimmed[start..=i];
                        if let Ok(value) = serde_json::from_str::<Value>(slice)
                            && value.is_object()
                        {
                            return Ok(slice.to_owned());
                        }
                        break;
                    }
                }
                _ => {}
            }
        }
    }
    Err(AppError::validation(
        "LLM_JSON_EXTRACT_FAILED",
        "could not extract JSON object from model output",
    ))
}

pub(crate) fn is_local_ollama_url(url: &Url) -> bool {
    matches!(url.host_str(), Some("127.0.0.1" | "localhost"))
        && url.port_or_known_default() == Some(11434)
}

pub(crate) fn parse_base_url(value: &str) -> Result<Url, ()> {
    let normalized = if value.ends_with('/') {
        value.to_owned()
    } else {
        format!("{value}/")
    };
    Url::parse(&normalized).map_err(|_| ())
}

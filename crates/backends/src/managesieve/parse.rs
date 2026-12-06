use super::*;

/// 解析 `CAPABILITY` / 初始问候返回的能力行集合。
///
/// 每行形如 `"STARTTLS"`、`"SASL" "PLAIN XOAUTH2"`、`"SIEVE" "fileinto copy"`。
#[must_use]
pub fn parse_capabilities(text: &str) -> ManageSieveCapabilities {
    let mut caps = ManageSieveCapabilities::default();
    for line in text.lines() {
        let line = line.trim();
        if line.starts_with("OK") || line.starts_with("NO") || line.starts_with("BYE") {
            break;
        }
        let tokens = parse_quoted_tokens(line);
        let Some(key) = tokens.first() else { continue };
        match key.to_ascii_uppercase().as_str() {
            "STARTTLS" => caps.starttls = true,
            "SASL" => {
                if let Some(values) = tokens.get(1) {
                    caps.sasl = values.split_whitespace().map(str::to_owned).collect();
                }
            }
            "SIEVE" => {
                if let Some(values) = tokens.get(1) {
                    caps.sieve_extensions = values.split_whitespace().map(str::to_owned).collect();
                }
            }
            "IMPLEMENTATION" => caps.implementation = tokens.get(1).cloned(),
            "VERSION" => caps.version = tokens.get(1).cloned(),
            _ => {}
        }
    }
    caps
}

/// 解析一行命令应答的状态（`OK` / `NO` / `BYE`，含可选 `[CODE]` 与信息）。
#[must_use]
pub fn parse_response_status(line: &str) -> Option<ManageSieveStatus> {
    let line = line.trim();
    let (keyword, rest) = match line.split_once(char::is_whitespace) {
        Some((kw, rest)) => (kw, rest.trim()),
        None => (line, ""),
    };
    match keyword.to_ascii_uppercase().as_str() {
        "OK" => Some(ManageSieveStatus::Ok),
        "NO" => {
            let (code, message) = split_response_code(rest);
            Some(ManageSieveStatus::No { code, message })
        }
        "BYE" => {
            let (code, message) = split_response_code(rest);
            Some(ManageSieveStatus::Bye { code, message })
        }
        _ => None,
    }
}

/// 构造 `PUTSCRIPT` 命令头（含同步字面量长度），脚本体单独写入。
///
/// 返回 `PUTSCRIPT "name" {<bytes>+}\r\n`，调用方随后写脚本字节与结尾 CRLF。
#[must_use]
pub fn putscript_command(name: &str, script_len: usize) -> String {
    format!(
        "PUTSCRIPT \"{}\" {{{script_len}+}}\r\n",
        escape_quoted(name)
    )
}

/// 构造 `CHECKSCRIPT` 命令头（同步字面量）。
#[must_use]
pub fn checkscript_command(script_len: usize) -> String {
    format!("CHECKSCRIPT {{{script_len}+}}\r\n")
}

/// 构造 `SETACTIVE` 命令。空名表示停用全部激活脚本。
#[must_use]
pub fn setactive_command(name: &str) -> String {
    format!("SETACTIVE \"{}\"\r\n", escape_quoted(name))
}

pub(crate) fn escape_quoted(value: &str) -> String {
    value.replace('\\', "\\\\").replace('"', "\\\"")
}

pub(crate) fn split_response_code(rest: &str) -> (Option<String>, String) {
    let rest = rest.trim();
    if let Some(stripped) = rest.strip_prefix('[')
        && let Some(end) = stripped.find(']')
    {
        let code = stripped[..end].to_owned();
        let message = stripped[end + 1..].trim().trim_matches('"').to_owned();
        return (Some(code), message);
    }
    (None, rest.trim_matches('"').to_owned())
}

/// 解析空格分隔、双引号包裹的 token 列表（ManageSieve 能力行用）。
pub(crate) fn parse_quoted_tokens(line: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut chars = line.chars().peekable();
    while let Some(&c) = chars.peek() {
        if c.is_whitespace() {
            chars.next();
            continue;
        }
        if c == '"' {
            chars.next();
            let mut value = String::new();
            while let Some(ch) = chars.next() {
                match ch {
                    '\\' => {
                        if let Some(escaped) = chars.next() {
                            value.push(escaped);
                        }
                    }
                    '"' => break,
                    _ => value.push(ch),
                }
            }
            tokens.push(value);
        } else {
            let mut value = String::new();
            while let Some(&ch) = chars.peek() {
                if ch.is_whitespace() {
                    break;
                }
                value.push(ch);
                chars.next();
            }
            tokens.push(value);
        }
    }
    tokens
}

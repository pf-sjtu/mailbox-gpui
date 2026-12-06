const ID_LIMIT: usize = 998;

/// 规范化一个现代 RFC 5322 Message-ID，可接收库存的无尖括号形式并保留原始大小写。
#[must_use]
pub fn normalize_imap_message_id(value: &str) -> Option<String> {
    let value = value.trim_matches([' ', '\t']);
    let identity = value
        .strip_prefix('<')
        .and_then(|value| value.strip_suffix('>'))
        .unwrap_or(value);
    if identity.len() > ID_LIMIT - 2 {
        return None;
    }
    let (left, right) = identity.split_once('@')?;
    let right_is_literal = right
        .strip_prefix('[')
        .and_then(|right| right.strip_suffix(']'))
        .is_some_and(|right| {
            !right.is_empty() && right.bytes().all(|byte| matches!(byte, 33..=90 | 94..=126))
        });
    (is_dot_atom(left) && (is_dot_atom(right) || right_is_literal)).then(|| format!("<{identity}>"))
}

fn is_dot_atom(value: &str) -> bool {
    value.split('.').all(|part| {
        !part.is_empty()
            && part
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || b"!#$%&'*+-/=?^_`{|}~".contains(&byte))
    })
}

/// 从具有完整邮件头边界的原始 MIME 中读取一个有效且唯一的 Message-ID。
#[must_use]
pub fn single_imap_message_id_header(raw_headers: &[u8]) -> Option<String> {
    if let HeaderIdentity::Single(value) = parse_message_id_headers(raw_headers, false) {
        return Some(value);
    }
    None
}

pub(super) enum HeaderIdentity {
    Missing,
    Invalid,
    Duplicate,
    Single(String),
}

pub(super) fn parse_message_id_headers(raw: &[u8], selected_only: bool) -> HeaderIdentity {
    let mut field_seen = false;
    let mut current_is_id = false;
    let mut id = None::<Vec<u8>>;
    let mut lines = raw.split_inclusive(|byte| *byte == b'\n');
    while let Some(line) = lines.next() {
        let Some(line) = line.strip_suffix(b"\r\n").or_else(|| {
            if selected_only {
                None
            } else {
                line.strip_suffix(b"\n")
            }
        }) else {
            return HeaderIdentity::Invalid;
        };
        if line.is_empty() {
            return if selected_only && lines.next().is_some() {
                HeaderIdentity::Invalid
            } else {
                id.map_or(HeaderIdentity::Missing, |id| finish_id(&id))
            };
        }
        if matches!(line.first(), Some(b' ' | b'\t')) {
            if !field_seen {
                return HeaderIdentity::Invalid;
            }
            if let Some(id) = id.as_mut().filter(|_| current_is_id) {
                if id.len().saturating_add(line.len()) > ID_LIMIT {
                    return HeaderIdentity::Invalid;
                }
                id.extend_from_slice(line);
            }
            continue;
        }
        let Some(colon) = line.iter().position(|byte| *byte == b':') else {
            return HeaderIdentity::Invalid;
        };
        let name = &line[..colon];
        if name.is_empty() || !name.iter().all(u8::is_ascii_graphic) {
            return HeaderIdentity::Invalid;
        }
        field_seen = true;
        current_is_id = name.eq_ignore_ascii_case(b"Message-ID");
        if current_is_id {
            if id.is_some() {
                return HeaderIdentity::Duplicate;
            }
            let value = &line[colon + 1..];
            if value.len() > ID_LIMIT {
                return HeaderIdentity::Invalid;
            }
            id = Some(value.to_vec());
        } else if selected_only {
            return HeaderIdentity::Invalid;
        }
    }
    // 有些服务器（如 GreenMail）省去了选取头部的最后一个空行。
    // 只有已核对选择器、字节数的独立 literal 可以用其边界结束。
    if selected_only && let Some(id) = id {
        return finish_id(&id);
    }
    HeaderIdentity::Invalid
}

fn finish_id(id: &[u8]) -> HeaderIdentity {
    let Ok(id) = std::str::from_utf8(id) else {
        return HeaderIdentity::Invalid;
    };
    let id = id.trim_matches([' ', '\t']);
    if !(id.starts_with('<') && id.ends_with('>')) {
        return HeaderIdentity::Invalid;
    }
    normalize_imap_message_id(id).map_or(HeaderIdentity::Invalid, HeaderIdentity::Single)
}

use std::{collections::HashMap, ops::Range};

pub(super) fn references(html: &str) -> impl Iterator<Item = (Range<usize>, Vec<u8>)> + '_ {
    html.match_indices(':').filter_map(|(colon, _)| {
        let start = colon.checked_sub(3)?;
        let scheme = html.get(start..colon)?;
        let before = html.as_bytes().get(start.wrapping_sub(1));
        if !scheme.eq_ignore_ascii_case("cid")
            || before.is_some_and(|byte| {
                !matches!(byte, b'\'' | b'"' | b'=' | b'(') && !byte.is_ascii_whitespace()
            })
        {
            return None;
        }
        let tail = &html[colon + 1..];
        let length = if tail.starts_with('<') {
            tail.find('>')? + 1
        } else {
            tail.find(|ch: char| {
                ch.is_ascii_whitespace() || matches!(ch, '\'' | '"' | '>' | ')' | '<')
            })
            .unwrap_or(tail.len())
        };
        let id = decode(&tail.as_bytes()[..length]);
        let id = id
            .strip_prefix(b"<")
            .and_then(|bare| bare.strip_suffix(b">"))
            .unwrap_or(&id);
        (!id.is_empty()).then(|| (start..colon + 1 + length, id.to_vec()))
    })
}

fn decode(mut encoded: &[u8]) -> Vec<u8> {
    let mut decoded = Vec::with_capacity(encoded.len());
    while let Some((&byte, rest)) = encoded.split_first() {
        if byte == b'%'
            && let Some((high, low)) = rest.first().zip(rest.get(1))
            && let Some((high, low)) = char::from(*high)
                .to_digit(16)
                .zip(char::from(*low).to_digit(16))
        {
            decoded.push(u8::try_from(high * 16 + low).expect("两个十六进制数位组成一个字节"));
            encoded = &rest[2..];
        } else {
            decoded.push(byte);
            encoded = rest;
        }
    }
    decoded
}

pub(super) fn resolve(
    html: &str,
    references: Vec<(Range<usize>, Vec<u8>)>,
    images: &HashMap<String, String>,
) -> String {
    let mut output = String::with_capacity(html.len());
    let mut position = 0;
    for (range, id) in references {
        if range.start < position {
            continue;
        }
        let Some(data_uri) = str::from_utf8(&id).ok().and_then(|id| images.get(id)) else {
            continue;
        };
        output.push_str(&html[position..range.start]);
        output.push_str(data_uri);
        position = range.end;
    }
    output.push_str(&html[position..]);
    output
}

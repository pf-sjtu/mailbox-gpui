//! 邮件列表预览的图片占位清理和损坏检测。

use std::borrow::Cow;

/// 移除 Exchange 预览和纯文本正文里的内嵌图片标记。
#[must_use]
pub fn strip_image_placeholders(text: &str) -> Cow<'_, str> {
    let mut output = String::new();
    let mut copied = 0;
    for (start, _) in text.match_indices('[') {
        if start < copied {
            continue;
        }
        let tail = &text[start + 1..];
        let end = tail.find([']', '[', '\r', '\n']).unwrap_or(tail.len());
        let label = tail[..end].trim();
        let kind = label.split_once(':').map_or(label, |(kind, _)| kind.trim());
        let named_marker = ["cid", "image", "inline image", "图片", "内嵌图片"]
            .iter()
            .any(|value| kind.eq_ignore_ascii_case(value))
            && (!kind.eq_ignore_ascii_case("cid") || label.contains(':'));
        if !(named_marker || outlook_image_name(label)) {
            continue;
        }
        // 服务器可能在预览字符上限处截断一枚标记。
        if end != tail.len() && tail.as_bytes()[end] != b']' {
            continue;
        }
        output.push_str(&text[copied..start]);
        output.push(' ');
        copied = start + 1 + end + usize::from(end != tail.len());
    }
    if copied == 0 {
        return Cow::Borrowed(text);
    }
    output.push_str(&text[copied..]);
    Cow::Owned(output)
}

fn outlook_image_name(label: &str) -> bool {
    let Some((name, extension)) = label.split_once('.') else {
        return false;
    };
    let Some((prefix, number)) = name.get(..5).zip(name.get(5..)) else {
        return false;
    };
    prefix.eq_ignore_ascii_case("image")
        && !number.is_empty()
        && number.bytes().all(|byte| byte.is_ascii_digit())
        && ["png", "jpg", "jpeg", "gif", "bmp"]
            .iter()
            .any(|value| extension.eq_ignore_ascii_case(value))
}

/// 是否有旧解码留下的替换字符或可丢弃的图片标记。
#[must_use]
pub fn damaged_preview(text: &str) -> bool {
    text.contains('\u{fffd}') || matches!(strip_image_placeholders(text), Cow::Owned(_))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn removes_generated_image_alt_but_keeps_other_bracketed_text() {
        let text = "[通知] [image003.PNG] [image: staff poster] [内嵌图片] 中文页脚 [photo.png]";
        assert_eq!(
            strip_image_placeholders(text)
                .split_whitespace()
                .collect::<Vec<_>>(),
            ["[通知]", "中文页脚", "[photo.png]"]
        );
        assert!(damaged_preview("[cid:logo@example.test] ����"));
        assert!(!damaged_preview("[通知] 中文页脚"));
    }
}

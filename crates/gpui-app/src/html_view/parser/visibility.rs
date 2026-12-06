//! 只读取用于判断可见性的邮件内联样式。

use super::Node;

pub(super) fn hidden(node: &Node) -> bool {
    node.attrs.iter().any(|(name, _)| name == "hidden")
        || node.attr("style").split(';').any(hidden_declaration)
}

fn hidden_declaration(declaration: &str) -> bool {
    let Some((property, value)) = declaration.split_once(':') else {
        return false;
    };
    let value = value.split('!').next().unwrap_or(value).trim();
    match property.trim().to_ascii_lowercase().as_str() {
        "display" => value.eq_ignore_ascii_case("none"),
        "visibility" => value.eq_ignore_ascii_case("hidden"),
        "mso-hide" => value.eq_ignore_ascii_case("all"),
        "opacity" => value.trim_end_matches('%').parse::<f64>() == Ok(0.),
        "max-height" | "font-size" => {
            let end = value.trim_end_matches(|c: char| c.is_ascii_alphabetic() || c == '%');
            end.parse::<f64>() == Ok(0.)
        }
        _ => false,
    }
}

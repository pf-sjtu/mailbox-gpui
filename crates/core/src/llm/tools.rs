use super::*;

/// 收件箱总结 tool 的 JSON Schema（扁平、低负担）。
#[must_use]
pub fn inbox_summary_tool_parameters_schema() -> Value {
    json!({
        "type": "object",
        "properties": {
            "overview": {
                "type": "string",
                "description": "中文文字概括。允许 Markdown：换行、**加粗**、- 或 1. 列表、行内 code；禁止 HTML"
            },
            "items": {
                "type": "array",
                "items": {
                    "type": "object",
                    "properties": {
                        "title": {
                            "type": "string",
                            "description": "条目短标题，可含 **加粗**"
                        },
                        "detail": {
                            "type": "string",
                            "description": "条目说明。允许 Markdown：换行、**加粗**、列表；引用邮件用 mN"
                        },
                        "refs": {
                            "type": "array",
                            "items": { "type": "string" },
                            "description": "邮件短引用，如 m1、m3，必须来自输入"
                        }
                    },
                    "required": ["title", "detail", "refs"],
                    "additionalProperties": false
                }
            }
        },
        "required": ["overview", "items"],
        "additionalProperties": false
    })
}

/// 构造 `submit_inbox_summary` tool。
#[must_use]
pub fn inbox_summary_submit_tool() -> LlmToolDefinition {
    LlmToolDefinition::function(
        "submit_inbox_summary",
        "提交收件箱重点摘要。overview/detail 可用 Markdown（加粗/换行/列表）。refs 只能使用输入中出现的 mN。",
        inbox_summary_tool_parameters_schema(),
    )
}

/// 单封邮件总结 tool schema。
#[must_use]
pub fn message_summary_tool_parameters_schema() -> Value {
    json!({
        "type": "object",
        "properties": {
            "bullets": {
                "type": "array",
                "items": { "type": "string" },
                "description": "中文要点，最多 3 条"
            },
            "importance": {
                "type": "integer",
                "minimum": 0,
                "maximum": 5,
                "description": "信息重要性与存档价值 0~5：0=100% 广告/垃圾/无价值群发；1=低价值通知/营销；2=一般通知、可读可不读；3=有用信息值得存档；4=需要本人关注或处理；5=紧急/关键（账户安全、金钱、截止期、直接对本人的请求）"
            }
        },
        "required": ["bullets", "importance"],
        "additionalProperties": false
    })
}

/// 构造 `submit_message_summary` tool。
#[must_use]
pub fn message_summary_submit_tool() -> LlmToolDefinition {
    LlmToolDefinition::function(
        "submit_message_summary",
        "提交单封邮件中文要点摘要（最多 3 条 bullets）与 0~5 重要度评分 importance。",
        message_summary_tool_parameters_schema(),
    )
}

/// 会话总结 tool schema。
#[must_use]
pub fn thread_summary_tool_parameters_schema() -> Value {
    json!({
        "type": "object",
        "properties": {
            "overview": { "type": "string", "description": "讨论脉络与结论" },
            "action_items": {
                "type": "array",
                "items": { "type": "string" },
                "description": "待办列表"
            }
        },
        "required": ["overview", "action_items"],
        "additionalProperties": false
    })
}

/// 构造 `submit_thread_summary` tool。
#[must_use]
pub fn thread_summary_submit_tool() -> LlmToolDefinition {
    LlmToolDefinition::function(
        "submit_thread_summary",
        "提交会话摘要：overview 与 action_items。",
        thread_summary_tool_parameters_schema(),
    )
}

/// 草稿回复 tool schema。
#[must_use]
pub fn draft_reply_tool_parameters_schema() -> Value {
    json!({
        "type": "object",
        "properties": {
            "body": {
                "type": "string",
                "description": "可编辑的邮件草稿正文"
            }
        },
        "required": ["body"],
        "additionalProperties": false
    })
}

/// 构造 `submit_draft_reply` tool。
#[must_use]
pub fn draft_reply_submit_tool() -> LlmToolDefinition {
    LlmToolDefinition::function(
        "submit_draft_reply",
        "提交可编辑的邮件草稿正文。",
        draft_reply_tool_parameters_schema(),
    )
}

/// 退订候选 tool schema。
#[must_use]
pub fn unsubscribe_tool_parameters_schema() -> Value {
    json!({
        "type": "object",
        "properties": {
            "items": {
                "type": "array",
                "items": {
                    "type": "object",
                    "properties": {
                        "message_id": { "type": "string" },
                        "service_name": { "type": "string", "description": "服务/品牌名" },
                        "unsubscribe_url": {
                            "type": "string",
                            "description": "http(s) 或 mailto 退订链接"
                        },
                        "confidence": {
                            "type": "number",
                            "description": "0-1 置信度"
                        }
                    },
                    "required": ["message_id", "service_name", "unsubscribe_url", "confidence"],
                    "additionalProperties": false
                }
            }
        },
        "required": ["items"],
        "additionalProperties": false
    })
}

/// 构造 `submit_unsubscribe_candidates` tool。
#[must_use]
pub fn unsubscribe_submit_tool() -> LlmToolDefinition {
    LlmToolDefinition::function(
        "submit_unsubscribe_candidates",
        "提交可退订邮件列表：服务名与退订链接。",
        unsubscribe_tool_parameters_schema(),
    )
}

/// 解析单封摘要 JSON：返回渲染文本与 0..=5 重要度。
///
/// `importance` 缺失、浮点、字符串或越出 0..=5 一律视为解析失败容忍 → `None`
///（上层保留未知评分），不做钳制以免把明显异常输出当成高/低分。
#[must_use]
pub fn parse_message_summary_json(json: &str) -> (String, Option<u8>) {
    let importance = serde_json::from_str::<Value>(json)
        .ok()
        .and_then(|value| value.get("importance").and_then(Value::as_u64))
        .and_then(|value| u8::try_from(value).ok())
        .filter(|value| *value <= 5);
    (format_message_summary_from_json(json), importance)
}

/// 将结构化单封摘要 JSON 渲染为 UI 可读文本。
#[must_use]
pub fn format_message_summary_from_json(json: &str) -> String {
    let Ok(value) = serde_json::from_str::<Value>(json) else {
        return json.trim().to_owned();
    };
    if let Some(bullets) = value.get("bullets").and_then(Value::as_array) {
        let lines: Vec<String> = bullets
            .iter()
            .filter_map(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| format!("- {s}"))
            .collect();
        if !lines.is_empty() {
            return lines.join("\n");
        }
    }
    if let Some(summary) = value.get("summary").and_then(Value::as_str) {
        return summary.trim().to_owned();
    }
    json.trim().to_owned()
}

/// 将结构化会话摘要 JSON 渲染为 UI 可读文本。
#[must_use]
pub fn format_thread_summary_from_json(json: &str) -> String {
    let Ok(value) = serde_json::from_str::<Value>(json) else {
        return json.trim().to_owned();
    };
    let mut parts = Vec::new();
    if let Some(overview) = value.get("overview").and_then(Value::as_str) {
        let overview = overview.trim();
        if !overview.is_empty() {
            parts.push(overview.to_owned());
        }
    }
    if let Some(items) = value.get("action_items").and_then(Value::as_array) {
        let lines: Vec<String> = items
            .iter()
            .filter_map(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| format!("- {s}"))
            .collect();
        if !lines.is_empty() {
            parts.push(format!("待办：\n{}", lines.join("\n")));
        }
    }
    if parts.is_empty() {
        json.trim().to_owned()
    } else {
        parts.join("\n\n")
    }
}

/// 将结构化草稿 JSON 取出 body。
#[must_use]
pub fn format_draft_reply_from_json(json: &str) -> String {
    let Ok(value) = serde_json::from_str::<Value>(json) else {
        return json.trim().to_owned();
    };
    if let Some(body) = value.get("body").and_then(Value::as_str) {
        return body.trim().to_owned();
    }
    json.trim().to_owned()
}

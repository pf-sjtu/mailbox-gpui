//! Jev 先验评分的判据与提问构造。
//!
//! 判据必须与 LLM 通道（`crates/service/src/ai/jobs/prompts.rs`）**逐条一致**：
//! Jev 只是同一标准的低成本先验，LLM 覆盖它时不该发生语义漂移。

use mailbox_storage::JevGradeStage;
use serde_json::{Value, json};

/// 6 档「长期存档价值」判据，与 LLM 单封总结 system prompt 完全一致。
pub(crate) const JEV_LEVELS: [&str; 6] = [
    "0 = 无存档价值：验证码、一次性登录链接、会话提醒等过期即失效，以及广告垃圾",
    "1 = 极低价值：营销促销、可忽略的订阅推送",
    "2 = 低价值：例行系统通知、一般资讯，读完无需留存",
    "3 = 有存档价值：账单、订单、报表、行业数据、工作资料，未来可能回查",
    "4 = 高存档价值：与本人直接相关的合同、财务、人事、重要往来记录",
    "5 = 最高存档价值：关键凭证、法律/财务/身份类不可替代记录",
];

/// 档位数量（`criteria` 长度即量规档数，供归一化使用）。
pub(crate) const fn jev_level_count() -> usize {
    JEV_LEVELS.len()
}

/// 单题指令。
///
/// **必须引用自己的 state 键**：判定题共享同一个 `state`，实测若只说「这封邮件」，
/// 模型会对同批所有题给出同一个答案。
pub(crate) fn jev_instructions(key: &str, stage: JevGradeStage) -> String {
    let scope = if stage.uses_body() {
        "已提供正文。"
    } else {
        "正文尚未下载，只有主题/发件人/时间/附件名等信封信息，请仅据此判断。"
    };
    format!(
        "评估 state 中 `{key}` 这封邮件的**长期存档价值**（不是紧急度）。{scope}\
         注意：验证码与登录提醒即使提示「紧急」也应评 0，因为过期后毫无留存意义。"
    )
}

/// 构造一批判定问题（每个 key 一题，题面引用该 key）。
pub(crate) fn jev_questions(keys: &[String], stage: JevGradeStage) -> Value {
    let criteria: Vec<Value> = JEV_LEVELS
        .iter()
        .map(|label| Value::String((*label).to_owned()))
        .collect();
    let mut questions = serde_json::Map::new();
    for key in keys {
        questions.insert(
            key.clone(),
            json!({
                "type": "score",
                "instructions": jev_instructions(key, stage),
                "criteria": criteria,
            }),
        );
    }
    Value::Object(questions)
}

/// 组装一条邮件的 `state` 文本（判据的输入侧）。
///
/// 正文级与 LLM 通道同源（`message_summary_user_text` 的版面）；
/// 信封级额外带上本地 snippet，因为此时没有正文可读。
pub(crate) fn jev_state_text(
    envelope: &mailbox_core::MessageEnvelope,
    snippet: Option<&str>,
    body: Option<&str>,
    attachment_names: &[String],
) -> String {
    let from_label = envelope.from.display_name.as_deref().map_or_else(
        || envelope.from.address.clone(),
        |name| format!("{name} <{}>", envelope.from.address),
    );
    let date_line = envelope
        .date_epoch
        .and_then(|epoch| chrono::DateTime::from_timestamp(epoch, 0))
        .map(|utc| {
            format!(
                "时间：{}\n",
                utc.with_timezone(&chrono::Local).format("%Y-%m-%d %H:%M")
            )
        })
        .unwrap_or_default();
    let attachment_line = if attachment_names.is_empty() {
        if envelope.has_attachment {
            "附件：有（附件内容不提供，仅告知存在）\n".to_owned()
        } else {
            String::new()
        }
    } else {
        format!("附件：{}\n", attachment_names.join("、"))
    };
    let content = match body {
        Some(body) if !body.trim().is_empty() => format!("正文：\n{body}"),
        _ => {
            let snippet = snippet.unwrap_or("").trim();
            if snippet.is_empty() {
                "正文：\n（未下载）".to_owned()
            } else {
                format!("正文：\n（未下载，仅有本地摘要）{snippet}")
            }
        }
    };
    format!(
        "主题：{}\n发件人：{from_label}\n{date_line}{attachment_line}\n{content}",
        envelope.subject
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use mailbox_core::EmailAddress;
    use uuid::Uuid;

    fn envelope() -> mailbox_core::MessageEnvelope {
        mailbox_core::MessageEnvelope {
            id: Uuid::new_v4(),
            account_id: Uuid::new_v4(),
            folder_id: Uuid::new_v4(),
            from: EmailAddress {
                display_name: Some("Alice".to_owned()),
                address: "alice@example.com".to_owned(),
            },
            subject: "验证码".to_owned(),
            snippet: "snippet".to_owned(),
            seen: false,
            flagged: false,
            pinned: false,
            has_attachment: true,
            date_epoch: Some(1_700_000_000),
            thread_id: None,
            rfc_message_id: None,
            in_reply_to: None,
            snoozed_until_epoch: None,
            category_bucket: None,
            sub_kind: None,
            extracted_code: None,
            is_vip: false,
        }
    }

    #[test]
    fn criteria_are_six_levels_matching_llm_rubric() {
        assert_eq!(jev_level_count(), 6);
        assert!(JEV_LEVELS[0].contains("验证码"));
        assert!(JEV_LEVELS[5].contains("法律"));
    }

    #[test]
    fn instructions_reference_their_own_state_key() {
        let body = jev_instructions("m3", JevGradeStage::Body);
        assert!(body.contains("`m3`"), "题面必须点名自己的 state 键：{body}");
        assert!(body.contains("已提供正文"));
        let envelope = jev_instructions("m1", JevGradeStage::Envelope);
        assert!(envelope.contains("`m1`"));
        assert!(envelope.contains("正文尚未下载"));
    }

    #[test]
    fn questions_carry_one_score_per_key_with_criteria() {
        let keys = vec!["m1".to_owned(), "m2".to_owned()];
        let questions = jev_questions(&keys, JevGradeStage::Envelope);
        let map = questions.as_object().expect("object");
        assert_eq!(map.len(), 2);
        assert_eq!(map["m2"]["criteria"].as_array().map(Vec::len), Some(6));
        assert_eq!(map["m1"]["type"], "score");
    }

    #[test]
    fn envelope_state_uses_snippet_and_marks_missing_body() {
        let text = jev_state_text(&envelope(), Some("本地摘要"), None, &[]);
        assert!(text.contains("主题：验证码"));
        assert!(text.contains("Alice <alice@example.com>"));
        assert!(text.contains("（未下载，仅有本地摘要）本地摘要"));
        assert!(text.contains("附件：有"));
    }

    #[test]
    fn body_state_prefers_body_and_lists_attachment_names() {
        let text = jev_state_text(
            &envelope(),
            Some("摘要"),
            Some("真实正文"),
            &["stmt.pdf".to_owned()],
        );
        assert!(text.contains("正文：\n真实正文"));
        assert!(text.contains("附件：stmt.pdf"));
        assert!(!text.contains("摘要"), "有正文时不再退化为 snippet");
    }
}

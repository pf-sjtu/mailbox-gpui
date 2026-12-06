//! 撰写与草稿相关的纯策略。

use std::{collections::HashMap, hash::BuildHasher, time::Duration};

use crate::Signature;

/// 草稿自动保存策略。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DraftAutosavePolicy {
    /// 自动保存间隔。
    pub interval: Duration,
}

impl Default for DraftAutosavePolicy {
    fn default() -> Self {
        Self {
            interval: Duration::from_secs(30),
        }
    }
}

impl DraftAutosavePolicy {
    /// 判断当前变更是否应触发自动保存。
    #[must_use]
    pub fn should_save(self, elapsed_since_last_save: Duration, has_changes: bool) -> bool {
        has_changes && elapsed_since_last_save >= self.interval
    }
}

/// 大附件直发策略。当前阶段不接云存储，超过硬上限时阻止直接发送。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LargeAttachmentPolicy {
    /// 提示阈值。
    pub warning_threshold_bytes: u64,
    /// 直发硬上限。
    pub hard_limit_bytes: u64,
}

impl Default for LargeAttachmentPolicy {
    fn default() -> Self {
        Self {
            warning_threshold_bytes: 25_000_000,
            hard_limit_bytes: 25_000_000,
        }
    }
}

impl LargeAttachmentPolicy {
    /// 按附件总大小给出直发、提示或阻止决策。
    #[must_use]
    pub fn evaluate<I>(self, attachment_sizes: I) -> LargeAttachmentDecision
    where
        I: IntoIterator<Item = u64>,
    {
        let total_bytes = attachment_sizes.into_iter().sum();
        if total_bytes > self.hard_limit_bytes {
            LargeAttachmentDecision::Block { total_bytes }
        } else if total_bytes > self.warning_threshold_bytes {
            LargeAttachmentDecision::Warn { total_bytes }
        } else {
            LargeAttachmentDecision::Direct
        }
    }
}

/// 大附件直发决策。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LargeAttachmentDecision {
    /// 可直接作为 MIME 附件发送。
    Direct,
    /// 可直发但应提示用户接近限制。
    Warn {
        /// 附件总字节数。
        total_bytes: u64,
    },
    /// 超过硬上限，需要中转服务或调整附件。
    Block {
        /// 附件总字节数。
        total_bytes: u64,
    },
}

/// 应用签名后的正文。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SignatureAppliedBody {
    /// 纯文本正文。
    pub text_body: String,
    /// HTML 正文。
    pub html_body: Option<String>,
}

/// 将签名追加到正文末尾；无签名时原样返回。
#[must_use]
pub fn apply_signature_to_body(
    text_body: &str,
    html_body: Option<&str>,
    signature: Option<&Signature>,
) -> SignatureAppliedBody {
    let Some(signature) = signature else {
        return SignatureAppliedBody {
            text_body: text_body.to_owned(),
            html_body: html_body.map(str::to_owned),
        };
    };
    SignatureAppliedBody {
        text_body: format!("{text_body}\n\n{}", signature.text_body),
        html_body: html_body.map(|html| {
            signature.html_body.as_deref().map_or_else(
                || html.to_owned(),
                |signature_html| format!("{html}{signature_html}"),
            )
        }),
    }
}

/// 模板渲染结果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RenderedTemplate {
    /// 渲染后的主题。
    pub subject: String,
    /// 渲染后的纯文本正文。
    pub text_body: String,
    /// 渲染后的 HTML 正文。
    pub html_body: Option<String>,
    /// 未解析的变量名。
    pub unresolved_variables: Vec<String>,
}

/// 渲染邮件模板变量，占位格式为 `{{key}}`；未知占位原样保留。
#[must_use]
pub fn render_mail_template<S: BuildHasher>(
    subject: &str,
    text_body: &str,
    html_body: Option<&str>,
    variables: &HashMap<String, String, S>,
) -> RenderedTemplate {
    let mut unresolved_variables = Vec::new();
    RenderedTemplate {
        subject: render_template_text(subject, variables, &mut unresolved_variables),
        text_body: render_template_text(text_body, variables, &mut unresolved_variables),
        html_body: html_body
            .map(|html| render_template_text(html, variables, &mut unresolved_variables)),
        unresolved_variables,
    }
}

fn render_template_text(
    input: &str,
    variables: &impl TemplateVariables,
    unresolved_variables: &mut Vec<String>,
) -> String {
    let mut rendered = String::with_capacity(input.len());
    let mut remainder = input;
    while let Some(start) = remainder.find("{{") {
        let (prefix, after_start) = remainder.split_at(start);
        rendered.push_str(prefix);
        let after_start = &after_start[2..];
        let Some(end) = after_start.find("}}") else {
            rendered.push_str("{{");
            rendered.push_str(after_start);
            return rendered;
        };
        let (raw_key, after_end) = after_start.split_at(end);
        let key = raw_key.trim();
        if let Some(value) = variables.variable(key) {
            rendered.push_str(value);
        } else {
            rendered.push_str("{{");
            rendered.push_str(raw_key);
            rendered.push_str("}}");
            if !key.is_empty() && !unresolved_variables.iter().any(|item| item == key) {
                unresolved_variables.push(key.to_owned());
            }
        }
        remainder = &after_end[2..];
    }
    rendered.push_str(remainder);
    rendered
}

trait TemplateVariables {
    fn variable(&self, key: &str) -> Option<&str>;
}

impl<S: BuildHasher> TemplateVariables for HashMap<String, String, S> {
    fn variable(&self, key: &str) -> Option<&str> {
        self.get(key).map(String::as_str)
    }
}

use super::*;

/// 归一化邮箱地址：小写、去首尾空白、本地部分去 `+tag`。
#[must_use]
pub fn normalize_email(address: &str) -> String {
    let trimmed = address.trim().to_ascii_lowercase();
    let Some((local, domain)) = trimmed.split_once('@') else {
        return trimmed;
    };
    let local = local.split_once('+').map_or(local, |(head, _)| head);
    format!("{local}@{domain}")
}

/// 提取邮箱域名（不含 `@`）。
#[must_use]
pub fn email_domain(address: &str) -> Option<String> {
    normalize_email(address)
        .split_once('@')
        .map(|(_, domain)| domain.to_owned())
}

/// 域名级匹配：`candidate` 等于 `pattern` 或为其子域。
#[must_use]
pub(crate) fn domain_matches(pattern: &str, candidate: &str) -> bool {
    let pattern = pattern.trim_start_matches('.').to_ascii_lowercase();
    let candidate = candidate.to_ascii_lowercase();
    candidate == pattern || candidate.ends_with(&format!(".{pattern}"))
}

/// 评估发件人是否命中黑白名单。黑名单优先于白名单；账户级与全局规则一起参与。
///
/// 同一发件人若同时命中黑、白名单，返回 `Blocked`（黑优先）。
#[must_use]
pub fn evaluate_sender(filters: &[SenderFilter], sender_address: &str) -> SenderListDecision {
    let normalized = normalize_email(sender_address);
    let domain = email_domain(sender_address).unwrap_or_default();
    let mut allowed = false;
    for filter in filters {
        let hit = match filter.scope {
            SenderFilterScope::Address => filter.pattern == normalized,
            SenderFilterScope::Domain => domain_matches(&filter.pattern, &domain),
        };
        if !hit {
            continue;
        }
        match filter.kind {
            SenderFilterKind::Block => return SenderListDecision::Blocked,
            SenderFilterKind::Allow => allowed = true,
        }
    }
    if allowed {
        SenderListDecision::Allowed
    } else {
        SenderListDecision::NoMatch
    }
}

/// 从邮件头解析服务端反垃圾信号。`headers` 为 `(name, value)` 列表，name 大小写不敏感。
#[must_use]
pub fn parse_spam_signals(headers: &[(String, String)]) -> SpamSignals {
    let mut signals = SpamSignals::default();
    for (name, value) in headers {
        let lname = name.trim().to_ascii_lowercase();
        let value = value.trim();
        match lname.as_str() {
            "x-spam-flag" => {
                if value.eq_ignore_ascii_case("yes") {
                    signals.flagged = true;
                }
            }
            "x-spam-status" => {
                if value.to_ascii_lowercase().starts_with("yes") {
                    signals.flagged = true;
                }
                if let Some(score) = parse_score_field(value) {
                    signals.score.get_or_insert(score);
                }
            }
            "x-spam-score" | "x-rspamd-score" => {
                if let Ok(score) = value
                    .split_whitespace()
                    .next()
                    .unwrap_or(value)
                    .parse::<f64>()
                {
                    signals.score = Some(score);
                }
            }
            "authentication-results" => {
                apply_authentication_results(value, &mut signals);
            }
            _ => {}
        }
    }
    signals
}

/// 从 `X-Spam-Status: Yes, score=5.1 ...` 一类字段提取 `score=`。
pub(crate) fn parse_score_field(value: &str) -> Option<f64> {
    value.split_whitespace().find_map(|token| {
        token
            .strip_prefix("score=")
            .and_then(|raw| raw.trim_end_matches(',').parse::<f64>().ok())
    })
}

/// 解析 `Authentication-Results` 中的 spf/dkim/dmarc 结果。
pub(crate) fn apply_authentication_results(value: &str, signals: &mut SpamSignals) {
    for segment in value.split(';') {
        let segment = segment.trim();
        for (method, slot) in [
            ("spf=", &mut signals.spf),
            ("dkim=", &mut signals.dkim),
            ("dmarc=", &mut signals.dmarc),
        ] {
            if let Some(rest) = segment.strip_prefix(method) {
                let result = rest
                    .split_whitespace()
                    .next()
                    .unwrap_or(rest)
                    .to_ascii_lowercase();
                if !result.is_empty() {
                    *slot = Some(result);
                }
            }
        }
    }
}

/// 把文本切分为去重的小写 token（用于贝叶斯特征）。
#[must_use]
pub fn tokenize_for_bayes(text: &str) -> Vec<String> {
    let mut seen = std::collections::BTreeSet::new();
    for raw in text.split(|c: char| !c.is_alphanumeric()) {
        let token = raw.trim().to_ascii_lowercase();
        if token.len() >= 2 && token.len() <= 40 {
            seen.insert(token);
        }
    }
    seen.into_iter().collect()
}

impl BayesTokenCounts {
    /// 用一封邮件的 token 训练一个方向。
    pub fn train(&mut self, tokens: &[String], label: BayesLabel) {
        match label {
            BayesLabel::Spam => {
                self.spam_messages += 1;
                for token in tokens {
                    *self.spam.entry(token.clone()).or_insert(0) += 1;
                }
            }
            BayesLabel::Ham => {
                self.ham_messages += 1;
                for token in tokens {
                    *self.ham.entry(token.clone()).or_insert(0) += 1;
                }
            }
        }
    }

    /// 估计一封邮件为垃圾的概率（0.0-1.0）。未训练任一方向时返回 `None`。
    ///
    /// 使用带 Laplace 平滑的多项式朴素贝叶斯，按对数概率比计算，避免下溢。
    #[must_use]
    pub fn spam_probability(&self, tokens: &[String]) -> Option<f64> {
        if self.spam_messages == 0 || self.ham_messages == 0 {
            return None;
        }
        let total = f64::from(self.spam_messages + self.ham_messages);
        let mut log_spam = (f64::from(self.spam_messages) / total).ln();
        let mut log_ham = (f64::from(self.ham_messages) / total).ln();
        let spam_total: u32 = self.spam.values().sum();
        let ham_total: u32 = self.ham.values().sum();
        let vocab = self.vocabulary_size();
        for token in tokens {
            let spam_count = f64::from(self.spam.get(token).copied().unwrap_or(0));
            let ham_count = f64::from(self.ham.get(token).copied().unwrap_or(0));
            log_spam += ((spam_count + 1.0) / (f64::from(spam_total) + vocab)).ln();
            log_ham += ((ham_count + 1.0) / (f64::from(ham_total) + vocab)).ln();
        }
        // sigmoid(log_spam - log_ham)
        let diff = log_spam - log_ham;
        Some(1.0 / (1.0 + (-diff).exp()))
    }

    pub(crate) fn vocabulary_size(&self) -> f64 {
        let mut vocab: std::collections::BTreeSet<&String> = self.spam.keys().collect();
        vocab.extend(self.ham.keys());
        let count = u32::try_from(vocab.len().max(1)).unwrap_or(u32::MAX);
        f64::from(count)
    }
}

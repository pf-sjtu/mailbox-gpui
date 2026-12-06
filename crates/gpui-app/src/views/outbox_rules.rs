use super::operations::OutboxRow;
use mailbox_service::message::OutboxControl;
use serde::{Deserialize, Serialize};
use std::{cmp::Ordering, collections::HashSet};

#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub(crate) enum OutboxSort {
    #[default]
    Newest,
    Oldest,
    Status,
    Account,
}

impl OutboxSort {
    pub(super) const ALL: [Self; 4] = [Self::Newest, Self::Oldest, Self::Status, Self::Account];

    pub(super) const fn label(self) -> &'static str {
        match self {
            Self::Newest => "native.search.sortNewest",
            Self::Oldest => "native.search.sortOldest",
            Self::Status => "outbox.sortStatus",
            Self::Account => "outbox.sortAccount",
        }
    }

    pub(super) const fn short_label(self) -> &'static str {
        match self {
            Self::Newest => "native.search.sortShortNewest",
            Self::Oldest => "native.search.sortShortOldest",
            _ => self.label(),
        }
    }

    pub(super) fn compare(self, left: &OutboxRow, right: &OutboxRow) -> Ordering {
        let newest = || right.epoch.cmp(&left.epoch);
        let order = match self {
            Self::Newest => newest(),
            Self::Oldest => left.epoch.cmp(&right.epoch),
            Self::Status => left
                .status_order()
                .cmp(&right.status_order())
                .then_with(newest),
            Self::Account => left
                .account_label
                .to_lowercase()
                .cmp(&right.account_label.to_lowercase())
                .then_with(newest),
        };
        order.then_with(|| left.id.cmp(&right.id))
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum OutboxFilter {
    #[default]
    All,
    Attention,
    Scheduled,
    InProgress,
    Verification,
}

impl OutboxFilter {
    pub(super) const ALL: [Self; 5] = [
        Self::All,
        Self::Attention,
        Self::Scheduled,
        Self::InProgress,
        Self::Verification,
    ];

    pub(super) const fn label(self) -> &'static str {
        match self {
            Self::All => "outbox.filterAll",
            Self::Attention => "outbox.filterAttention",
            Self::Scheduled => "outbox.filterScheduled",
            Self::InProgress => "outbox.filterInProgress",
            Self::Verification => "outbox.filterVerification",
        }
    }

    pub(super) fn matches(self, row: &OutboxRow) -> bool {
        match self {
            Self::All => true,
            Self::Attention => row.needs_attention(),
            Self::Scheduled => row.scheduled(),
            Self::InProgress => matches!(row.status.as_str(), "sending" | "running"),
            Self::Verification => row.status == "needs_verification",
        }
    }
}

#[derive(Default)]
pub(super) struct OutboxUi {
    pub sort: OutboxSort,
    pub filter: OutboxFilter,
    pub checked: HashSet<String>,
    pub selected: Option<String>,
    pub attention: usize,
    pub show_code: bool,
}

impl OutboxRow {
    pub(super) fn is_sync(&self) -> bool {
        self.kind == "writeback"
    }

    pub(super) fn scheduled(&self) -> bool {
        self.kind == "schedule" && matches!(self.status.as_str(), "pending" | "scheduled")
    }

    pub(super) fn needs_attention(&self) -> bool {
        matches!(self.status.as_str(), "failed" | "needs_verification")
    }

    fn status_order(&self) -> u8 {
        match self.status.as_str() {
            "failed" => 0,
            "needs_verification" => 1,
            _ if self.scheduled() => 2,
            "running" | "sending" => 3,
            _ => 4,
        }
    }

    pub(super) fn can(&self, action: OutboxControl) -> bool {
        self.is_sync()
            && match action {
                OutboxControl::Retry => {
                    self.status == "failed"
                        && (self.operation.as_deref() != Some("move")
                            || (self.target.is_some() && self.current_folder == self.target))
                }
                OutboxControl::Verify => self.status == "needs_verification",
                OutboxControl::Discard => matches!(
                    self.status.as_str(),
                    "pending" | "failed" | "needs_verification"
                ),
            }
    }

    pub(super) fn reason_code(&self) -> Option<String> {
        let raw = self.error.as_deref()?;
        serde_json::from_str::<serde_json::Value>(raw)
            .ok()
            .and_then(|value| value.get("code")?.as_str().map(str::to_owned))
            .or_else(|| {
                (!raw.is_empty()
                    && raw
                        .bytes()
                        .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == b'_'))
                .then(|| raw.to_owned())
            })
    }

    pub(super) fn status_label(&self) -> &'static str {
        self.reason_code()
            .as_deref()
            .and_then(Self::reason_label)
            .unwrap_or_else(|| match self.status.as_str() {
                "needs_verification" => "outbox.statusVerify",
                "failed" => "outbox.statusFailed",
                "sending" => "outbox.statusSending",
                "running" => "outbox.statusSyncing",
                _ if self.scheduled() => "outbox.statusScheduled",
                _ => "outbox.statusPending",
            })
    }

    pub(super) fn reason_label(code: &str) -> Option<&'static str> {
        Some(match code {
            "EWS_ITEM_NOT_FOUND" | "EWS_MOVE_MESSAGE_ID_UNAVAILABLE" | "EWS_ITEM_ID_MISSING" => {
                "outbox.reasonEwsMissing"
            }
            "EWS_MOVE_PARENT_MISMATCH" => "outbox.reasonEwsElsewhere",
            "EWS_MOVE_STILL_IN_SOURCE" => "outbox.reasonEwsInSource",
            "EWS_MOVE_TARGET_AMBIGUOUS" | "EWS_MOVE_TARGET_IDENTITY_MISMATCH" => {
                "outbox.reasonEwsAmbiguous"
            }
            "OUTBOX_IMAP_UID_MISSING" | "OUTBOX_IMAP_UID_UNAVAILABLE" => "outbox.reasonImapUid",
            "OUTBOX_IMAP_FLAGS_MISMATCH" => "outbox.reasonImapFlags",
            _ => return None,
        })
    }
}

pub(super) fn targets(
    rows: &[OutboxRow],
    selected: &HashSet<String>,
    action: OutboxControl,
) -> Vec<(String, String)> {
    rows.iter()
        .filter(|row| selected.contains(&row.id) && row.can(action))
        .map(|row| (row.account.clone(), row.id.clone()))
        .collect()
}

pub(super) struct OutboxQuery {
    terms: Vec<(Option<String>, String)>,
    pub unsupported: Vec<String>,
}

impl OutboxQuery {
    pub(super) fn parse(text: &str) -> Self {
        let mut parsed = Self {
            terms: Vec::new(),
            unsupported: Vec::new(),
        };
        for term in mailbox_service::split_search_tokens(text) {
            if let Some((operator, value)) = term.split_once(':') {
                let operator = operator.to_lowercase();
                if matches!(operator.as_str(), "subject" | "to" | "account") {
                    parsed.terms.push((
                        Some(operator),
                        mailbox_service::unquote_search_value(value).to_lowercase(),
                    ));
                } else {
                    parsed.unsupported.push(operator);
                }
            } else {
                parsed.terms.push((
                    None,
                    mailbox_service::unquote_search_value(&term).to_lowercase(),
                ));
            }
        }
        parsed
    }

    pub(super) fn matches(&self, row: &OutboxRow) -> bool {
        let subject = row.subject.as_deref().unwrap_or_default().to_lowercase();
        let accounts = row.account_label.to_lowercase();
        let recipients = row.recipients.to_lowercase();
        self.terms
            .iter()
            .all(|(field, value)| match field.as_deref() {
                Some("subject") => subject.contains(value),
                Some("to") => recipients.contains(value),
                Some("account") => accounts.contains(value),
                _ => {
                    subject.contains(value)
                        || accounts.contains(value)
                        || recipients.contains(value)
                }
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn time_and_account_ordering_and_outbox_search_fields() {
        let mut rows = [
            OutboxRow {
                id: "scheduled".to_owned(),
                kind: "schedule".to_owned(),
                status: "pending".to_owned(),
                subject: Some("Quarterly update".to_owned()),
                recipients: "Research Desk <desk@example.test>".to_owned(),
                account_label: "West Research".to_owned(),
                epoch: 20,
                ..OutboxRow::default()
            },
            OutboxRow {
                id: "sending".to_owned(),
                kind: "send".to_owned(),
                status: "sending".to_owned(),
                account_label: "East Operations".to_owned(),
                epoch: 10,
                ..OutboxRow::default()
            },
        ];
        rows.sort_by(|left, right| OutboxSort::Newest.compare(left, right));
        assert_eq!(rows[0].id, "scheduled");
        rows.sort_by(|left, right| OutboxSort::Oldest.compare(left, right));
        assert_eq!(rows[0].id, "sending");
        rows.reverse();
        rows.sort_by(|left, right| OutboxSort::Account.compare(left, right));
        assert_eq!(rows[0].id, "sending");
        assert!(OutboxFilter::InProgress.matches(&rows[0]));
        assert!(OutboxFilter::Scheduled.matches(&rows[1]));
        assert!(!OutboxFilter::Attention.matches(&rows[1]));
        assert!(!OutboxFilter::Verification.matches(&rows[1]));
        let query =
            OutboxQuery::parse(r#"subject:"Quarterly update" to:desk@example.test account:west"#);
        assert!(query.matches(&rows[1]));
        assert!(!query.matches(&rows[0]));
        assert!(query.unsupported.is_empty());
    }

    #[test]
    fn sorts_filters_searches_and_limits_batch_to_eligible_checked_rows() {
        let writeback = |id: &str, status: &str, epoch| OutboxRow {
            id: id.to_owned(),
            kind: "writeback".to_owned(),
            status: status.to_owned(),
            account_label: "Operations".to_owned(),
            epoch,
            ..OutboxRow::default()
        };
        let mut rows = vec![
            writeback("active", "running", 10),
            writeback("needs", "needs_verification", 20),
            writeback("failed", "failed", 5),
        ];
        rows.sort_by(|left, right| OutboxSort::Status.compare(left, right));
        assert_eq!(
            rows.iter().map(|row| row.id.as_str()).collect::<Vec<_>>(),
            ["failed", "needs", "active"]
        );
        assert_eq!(
            rows.iter()
                .filter(|row| OutboxFilter::Attention.matches(row))
                .count(),
            2
        );
        let checked = HashSet::from(["active".to_owned(), "needs".to_owned()]);
        assert_eq!(
            targets(&rows, &checked, OutboxControl::Discard),
            [(String::new(), "needs".to_owned())]
        );
        let query = OutboxQuery::parse("ACCOUNT:opera is:unread");
        assert!(query.matches(&rows[0]));
        assert_eq!(query.unsupported, ["is"]);
        assert_eq!(
            serde_json::from_str::<OutboxSort>(
                &serde_json::to_string(&OutboxSort::Account).unwrap()
            )
            .unwrap(),
            OutboxSort::Account
        );
    }
}

use super::*;

impl Shell {
    pub(crate) fn harness_prepare_outbox(&mut self, cx: &mut Context<Self>) {
        self.query.scope = crate::state::MailScope::Outbox;
        self.layout.narrow = Pane::List;
        self.outbox_ui = super::super::outbox_rules::OutboxUi::default();
        let Some(account) = self.state.accounts.first() else {
            return;
        };
        let now = 1_796_424_000;
        let folders = self
            .state
            .folders
            .get(&account.account_id)
            .into_iter()
            .flatten();
        let source = folders
            .clone()
            .find(|folder| folder.name == "Inbox")
            .map(|folder| folder.folder_id.clone());
        let target = folders
            .clone()
            .find(|folder| folder.name == "Projects")
            .or_else(|| folders.last())
            .map(|folder| folder.folder_id.clone());
        let rows = [
            (
                "planned",
                "schedule",
                "pending",
                "12 月月度回顾与下次沟通安排",
                7_200,
                None,
            ),
            ("sending", "send", "sending", "项目进度和附件清单", 0, None),
            (
                "failed",
                "writeback",
                "failed",
                "等待重试的星标更新",
                -400,
                None,
            ),
            (
                "verify",
                "writeback",
                "needs_verification",
                "【外部邮件】年度投资回顾与全球市场观察和下一年度展望会议材料汇总",
                -200,
                Some(r#"{"code":"EWS_ITEM_NOT_FOUND"}"#),
            ),
            (
                "missing",
                "writeback",
                "needs_verification",
                "需要等待账户同步的邮件",
                -300,
                Some(r#"{"code":"OUTBOX_IMAP_UID_MISSING"}"#),
            ),
        ];
        self.outbox = rows
            .into_iter()
            .map(|(id, kind, status, subject, offset, error)| OutboxRow {
                id: id.to_owned(),
                kind: kind.to_owned(),
                subject: Some(subject.to_owned()),
                status: status.to_owned(),
                error: error.map(str::to_owned),
                epoch: now + offset,
                account: account.account_id.clone(),
                account_label: account.email.clone(),
                source: source.clone(),
                target: target.clone(),
                verified_at: (id == "verify").then_some(now),
                attempts: if id == "verify" { 3 } else { 0 },
                operation: (kind == "writeback")
                    .then(|| if id == "verify" { "move" } else { "set_flags" }.to_owned()),
                recipients: "research@example.test".to_owned(),
                body: "大家好，附件包含本月项目进度与下个月的沟通安排。".to_owned(),
                ..OutboxRow::default()
            })
            .collect();
        self.outbox_ui.attention = self
            .outbox
            .iter()
            .filter(|row| row.needs_attention())
            .count();
        cx.notify();
    }

    pub(crate) fn harness_outbox_sorted(&self) -> bool {
        self.outbox_ui.sort == super::super::outbox_rules::OutboxSort::Status
    }

    pub(crate) fn harness_outbox_filtered(&self) -> bool {
        self.outbox_ui.filter == OutboxFilter::Verification
    }

    pub(crate) fn harness_outbox_selected(&self) -> bool {
        self.outbox_ui.selected.as_deref() == Some("verify")
    }

    pub(crate) fn harness_outbox_menu_localized(&self) -> bool {
        self.harness_menu_signature().is_some_and(|(_, items)| {
            items.iter().map(|(label, _)| *label).eq([
                crate::actions::catalog::ActionId::ViewOutbox,
                crate::actions::catalog::ActionId::RetryOutbox,
                crate::actions::catalog::ActionId::VerifyOutbox,
                crate::actions::catalog::ActionId::DiscardOutbox,
            ]
            .into_iter()
            .map(|action| action.spec().label(self.i18n)))
        })
    }
}

//! 本地规则列表、只读预览与近期收件箱重应用。

mod render;

use gpui_kit::{Context, Window};
use mailbox_service::{
    dtos::{
        MailRuleDeleteRequestDto, MailRuleDto, MailRuleListRequestDto, MailRuleUpsertRequestDto,
        RulesPreviewRequestDto,
    },
    rules::{
        RulePreviewDetails, RulesApplyInboxRecentRequestDto, mail_rule_delete, mail_rule_list,
        mail_rule_upsert, rules_apply_inbox_recent, rules_preview_details,
    },
};

use super::{
    WorkspacesView, logic::preview_message, rules_edit::rule_request, rules_sieve::SieveState,
};

#[derive(Default)]
pub(super) struct RuleCenter {
    pub(super) account: Option<String>,
    pub(super) rows: Vec<MailRuleDto>,
    pub(super) preview: Option<RulePreviewDetails>,
    pub(super) sieve: SieveState,
    pub(super) show_sieve: bool,
}

const REAPPLY_LIMIT: u32 = 500;

impl WorkspacesView {
    pub(super) fn select_rule_account(&mut self, account: String) {
        if self.rule.account.as_ref() != Some(&account) {
            self.rule = RuleCenter {
                account: Some(account),
                ..RuleCenter::default()
            };
        }
    }

    pub(super) fn load_rules(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(account) = self.account(self.rule.account.as_deref()) else {
            return;
        };
        let id = account.account_id.clone();
        self.select_rule_account(id.clone());
        if self.rule.show_sieve {
            self.load_sieve(false, window, cx);
        } else {
            self.load_local_rules(id, window, cx);
        }
    }

    pub(super) fn load_local_rules(
        &mut self,
        id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.read(
            mail_rule_list(MailRuleListRequestDto { account_id: id }),
            |this, mut rules, _, _| {
                rules.sort_by(|a, b| {
                    a.priority
                        .cmp(&b.priority)
                        .then_with(|| a.name.cmp(&b.name))
                        .then_with(|| a.id.cmp(&b.id))
                });
                this.rule.rows = rules;
            },
            window,
            cx,
        );
    }

    pub(super) fn save_rule(
        &mut self,
        request: MailRuleUpsertRequestDto,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.account_write(&request.account_id) {
            return;
        }
        let account_id = request.account_id.clone();
        self.blocking(
            move || mail_rule_upsert(request),
            move |this, _, w, cx| {
                this.rule.preview = None;
                this.rule.sieve.invalidate();
                this.done(this.text("规则已保存", "Rule saved"), w, cx);
                this.load_local_rules(account_id, w, cx);
            },
            window,
            cx,
        );
    }

    fn delete_rule(
        &mut self,
        id: String,
        name: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.form(
            self.text("删除规则", "Delete rule"),
            name,
            self.text("确认删除", "Delete rule"),
            vec![],
            move |this, _, w, cx| {
                let Some(account) = this
                    .rule
                    .account
                    .clone()
                    .filter(|id| this.account_write(id))
                else {
                    return;
                };
                let request = MailRuleDeleteRequestDto { id: id.clone() };
                this.blocking(
                    move || mail_rule_delete(request),
                    move |this, deleted, w, cx| {
                        if !deleted {
                            this.tell(this.text("规则未删除", "Rule was not deleted"), true, cx);
                            return;
                        }
                        this.rule.sieve.invalidate();
                        this.rule.preview = None;
                        this.done(this.text("规则已删除", "Rule deleted"), w, cx);
                        this.load_local_rules(account, w, cx);
                    },
                    w,
                    cx,
                );
            },
            window,
            cx,
        );
    }

    pub(super) fn run_rule_preview(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) =
            preview_message(self.snapshot.selected_message_id.as_deref()).map(str::to_owned)
        else {
            return;
        };
        self.rule.preview = None;
        self.run(
            rules_preview_details(RulesPreviewRequestDto {
                message_id: id.clone(),
            }),
            move |this, preview, _, _| {
                if this.snapshot.selected_message_id.as_ref() == Some(&id) {
                    this.rule.preview = Some(preview);
                }
            },
            window,
            cx,
        );
    }

    fn reapply_rules(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.reapply_rule(None, window, cx);
    }

    fn reapply_rule(
        &mut self,
        rule_id: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(account) = self.account(self.rule.account.as_deref()) else {
            return;
        };
        let id = account.account_id.clone();
        let name = rule_id
            .as_ref()
            .and_then(|id| self.rule.rows.iter().find(|rule| rule.id == *id))
            .map_or_else(
                || account.email.clone(),
                |rule| format!("{} · {}", account.email, rule.name),
            );
        let scope = format!("{} · {} {REAPPLY_LIMIT} {}", name, self.text("最多", "Up to"),
            self.text("封近期收件箱邮件。规则可能移动邮件、修改标志或对外转发。",
                "recent Inbox messages. Rules can move mail, change flags, or forward mail externally."));
        self.form(
            self.text("重新应用收件箱规则", "Reapply Inbox rules"),
            scope,
            self.text("确认重应用", "Reapply rules"),
            vec![],
            move |this, _, w, cx| {
                if !this.account_write(&id) {
                    return;
                }
                let request = RulesApplyInboxRecentRequestDto {
                    account_id: id.clone(),
                    limit: Some(REAPPLY_LIMIT),
                };
                let target = rule_id.clone();
                this.run(
                    async move {
                        if let Some(rule) = target {
                            mailbox_service::rules::rule_apply_inbox_recent(request, &rule).await
                        } else {
                            rules_apply_inbox_recent(request).await
                        }
                    },
                    |this, receipt, w, cx| {
                        this.done(
                            format!(
                                "{} · {}",
                                this.text("已应用到邮件数", "Messages affected"),
                                receipt.applied
                            ),
                            w,
                            cx,
                        );
                    },
                    w,
                    cx,
                );
            },
            window,
            cx,
        );
    }

    fn change_rule(
        &mut self,
        index: usize,
        enabled: Option<bool>,
        priority: Option<i64>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(rule) = self.rule.rows.get(index) {
            let mut request = rule_request(rule);
            request.enabled = enabled.unwrap_or(request.enabled);
            request.priority = priority.unwrap_or(request.priority);
            if enabled == Some(true)
                && request
                    .actions
                    .iter()
                    .any(|action| matches!(action.kind.as_str(), "forward" | "vacation"))
            {
                self.confirm_rule_outbound(request, window, cx);
            } else {
                self.save_rule(request, window, cx);
            }
        }
    }
}

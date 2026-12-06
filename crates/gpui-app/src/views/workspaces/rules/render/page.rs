//! 规则列表、作用账户和预览入口。
use super::{WorkspacesView, preview_message};
use crate::views::{
    WorkspaceRoute,
    ui::{self, feedback, view_state},
    workspaces::widgets::{column, row},
};
use gpui_kit::{Context, Div, IntoElement, ParentElement, Styled};

impl WorkspacesView {
    #[expect(
        clippy::too_many_lines,
        reason = "视图按阅读顺序声明控件、状态和对应动作"
    )]
    pub(in crate::views::workspaces) fn render_rules(
        &self,
        narrow: bool,
        wide: bool,
        cx: &Context<Self>,
    ) -> Div {
        let account = self.account(self.rule.account.as_deref());
        let writable = account.is_some_and(|a| self.account_write(&a.account_id));
        // 账户 DTO 的协议字段为 `ProtocolKind` 的 Debug 名（如 `ImapSmtp`），旧值兼容保留。
        let imap = account
            .is_some_and(|a| matches!(a.protocol.as_str(), "ImapSmtp" | "imap" | "imap_smtp"));
        let accounts = if narrow && account.is_some() {
            self.rule_account_picker(cx)
        } else {
            self.account_controls(self.rule.account.as_deref(), cx)
        };
        let root = column().child(accounts).child(
            ui::segmented(self.snapshot.theme)
                .self_start()
                .child(self.on_control(
                    ui::segment(
                        "rule-local",
                        self.text("本地规则", "Local rules"),
                        !self.rule.show_sieve,
                        self.snapshot.theme,
                    ),
                    self.idle(),
                    |this, w, cx| {
                        this.rule.show_sieve = false;
                        this.load_rules(w, cx);
                    },
                    cx,
                ))
                .child(self.on_control(
                    ui::segment(
                        "rule-sieve",
                        "Sieve",
                        self.rule.show_sieve,
                        self.snapshot.theme,
                    ),
                    imap && self.idle(),
                    |this, w, cx| {
                        this.rule.show_sieve = true;
                        this.load_sieve(false, w, cx);
                    },
                    cx,
                )),
        );
        if self.rule.show_sieve && imap {
            return root.child(self.render_sieve(writable, cx));
        }
        let new_rule = self.button(
            "rule-create",
            self.text("新建规则", "New rule"),
            true,
            writable,
            |this, w, cx| this.edit_rule(None, w, cx),
            cx,
        );
        let state = self.list_state(!self.rule.rows.is_empty());
        if state == view_state::ListState::Failed {
            return root.child(
                self.list_failure(
                    self.snapshot.i18n.text("native.b3.couldntLoadRules"),
                    self.snapshot
                        .i18n
                        .text("native.b3.localRulesForTheSelectedAccountAreUnavailable"),
                    cx,
                ),
            );
        }
        if state == view_state::ListState::Empty && self.rule.preview.is_none() {
            let (reason, action) = if writable {
                (
                    self.snapshot
                        .i18n
                        .text("native.b3.noLocalRulesHaveBeenCreatedForThis"),
                    new_rule.into_any_element(),
                )
            } else {
                (
                    self.snapshot
                        .i18n
                        .text("native.b3.selectAConnectedAccountThatAllowsEditing2"),
                    self.button(
                        "rule-open-accounts",
                        self.snapshot.i18n.text("native.b3.openAccountSettings"),
                        false,
                        self.idle(),
                        |this, w, cx| {
                            this.navigate_tool_setting(crate::views::SettingsTab::Accounts, w, cx);
                        },
                        cx,
                    )
                    .into_any_element(),
                )
            };
            return root.child(view_state::empty(
                self.snapshot.i18n.text("native.b3.noRulesHere"),
                reason,
                action,
                self.snapshot.theme,
            ));
        }
        let preview_available =
            preview_message(self.snapshot.selected_message_id.as_deref()).is_some();
        let preview = self
            .rule
            .preview
            .as_ref()
            .map(|preview| self.render_preview(preview, cx));
        let list = root
            .children(self.cached_read_failure(
                state == view_state::ListState::Content,
                self.snapshot.i18n.text("native.b3.couldntLoadRules"),
                cx,
            ))
            .child(
                row()
                    .child(new_rule)
                    .child(self.button(
                        "rule-preview",
                        self.text("预览选中邮件", "Preview selected mail"),
                        false,
                        self.idle() && preview_available,
                        Self::run_rule_preview,
                        cx,
                    ))
                    .child(self.button(
                        "rule-reapply",
                        self.text("重应用近期收件箱", "Reapply to recent Inbox"),
                        false,
                        writable && !self.rule.rows.is_empty(),
                        Self::reapply_rules,
                        cx,
                    )),
            )
            .children(
                (!preview_available && state == view_state::ListState::Content).then(|| {
                    row()
                        .child(feedback::inline(
                            feedback::Tone::Info,
                            self.snapshot
                                .i18n
                                .text("native.b3.openAMessageInMailToPreviewThese"),
                            self.snapshot.theme,
                        ))
                        .child(self.button(
                            "rule-select-preview-mail",
                            self.snapshot.i18n.text("native.b3.goToMail"),
                            false,
                            self.idle(),
                            |this, w, cx| this.navigate_from_tool(WorkspaceRoute::Mail, w, cx),
                            cx,
                        ))
                }),
            )
            .children(
                (!wide)
                    .then(|| {
                        self.rule
                            .preview
                            .as_ref()
                            .map(|preview| self.render_preview(preview, cx))
                    })
                    .flatten(),
            )
            .children(
                self.rule
                    .rows
                    .iter()
                    .enumerate()
                    .map(|(index, rule)| self.render_rule(index, rule, writable, cx)),
            );
        Self::tool_list_detail(list, if wide { preview } else { None })
    }
}

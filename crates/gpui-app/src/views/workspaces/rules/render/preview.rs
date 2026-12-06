//! 规则命中、有效动作和预览说明。
use super::summary::field_text;
use super::{WorkspacesView, action_text, folder_presentation, row, ui};
use gpui_kit::{Context, Div, ParentElement, Styled, div, px};
use mailbox_core::RuleOutcome;
use mailbox_service::rules::RulePreviewDetails;

impl WorkspacesView {
    pub(super) fn render_preview(&self, preview: &RulePreviewDetails, cx: &Context<Self>) -> Div {
        let i18n = self.snapshot.i18n;
        let shell = self.shell.upgrade();
        let folders = shell
            .as_ref()
            .and_then(|shell| {
                shell
                    .read(cx)
                    .state
                    .folders
                    .get(self.rule.account.as_deref()?)
            })
            .map_or(&[][..], Vec::as_slice);
        let names = folder_presentation::display(folders, i18n);
        self.card()
            .max_w(px(ui::WORKSPACE_CONTENT_WIDTH))
            .child(self.heading(self.text("选中邮件的预览", "Selected mail preview")))
            .children((!preview.mail_headers_available).then(|| {
                self.hint(self.text(
                    "邮件头尚未缓存，部分规则只能等待判断。",
                    "Headers are not cached. Some rules cannot be evaluated yet.",
                ))
            }))
            .children(preview.steps.iter().map(|step| {
                let status = match step.outcome {
                    RuleOutcome::Matched => self.text("命中", "Matched"),
                    RuleOutcome::Unmatched => self.text("未命中", "No match"),
                    RuleOutcome::WaitingForHeaders => {
                        self.text("等待邮件头", "Waiting for headers")
                    }
                };
                row()
                    .child(div().child(step.name.clone()))
                    .child(self.hint(status))
                    .child(
                        self.hint(
                            step.fields
                                .iter()
                                .map(|field| field_text(i18n, field))
                                .collect::<Vec<_>>()
                                .join(", "),
                        ),
                    )
                    .children(
                        step.stops_after_match
                            .then(|| self.hint(self.text("命中后停止", "Stops on match"))),
                    )
            }))
            .child(self.heading(self.text("有效动作", "Effective actions")))
            .children(
                preview
                    .actions
                    .is_empty()
                    .then(|| self.hint(self.text("无有效动作", "No effective actions"))),
            )
            .children(preview.actions.iter().map(|action| {
                self.hint(action_text(
                    i18n,
                    &action.kind,
                    &action.argument,
                    folders,
                    &names,
                ))
            }))
    }
}

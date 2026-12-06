//! 编译预览、远端版本和外发设置视图。

use gpui_kit::{Context, Div, ParentElement, div};

use super::{WorkspacesView, preview_message};
use crate::views::workspaces::{
    row_target::{self, ToolObject, ToolRowScope, ToolTarget},
    widgets::{column, row},
};

impl WorkspacesView {
    pub(in crate::views::workspaces) fn render_sieve(
        &self,
        writable: bool,
        cx: &Context<Self>,
    ) -> Div {
        let sieve = &self.rule.sieve;
        let compile = sieve
            .diff
            .as_ref()
            .map(|diff| &diff.proposed)
            .or(sieve.compiled.as_ref());
        let can_deploy = sieve
            .diff
            .as_ref()
            .is_some_and(|diff| diff.changed && diff.proposed.rule_count > 0);
        column()
            .child(
                self.card()
                    .child(self.heading("ManageSieve"))
                    .children(self.list_error.as_deref().map(|error| {
                        self.read_failure(
                            self.text("读取 Sieve 规则未完成", "Sieve rules could not be read"),
                            self.text(
                                "已读取的本地规则仍可查看。",
                                "Previously loaded local rules are still available.",
                            ),
                            Some(error),
                            |this, w, cx| this.load_sieve(true, w, cx),
                            cx,
                        )
                    }))
                    .child(
                        row()
                            .child(self.button(
                                "sieve-remote",
                                self.text("读取远端版本与差异", "Compare remote versions"),
                                false,
                                self.idle(),
                                |this, w, cx| this.load_sieve(true, w, cx),
                                cx,
                            ))
                            .child(self.button(
                                "sieve-deploy",
                                self.text("部署", "Deploy"),
                                true,
                                writable && can_deploy,
                                Self::deploy_sieve,
                                cx,
                            )),
                    )
                    .children(
                        sieve
                            .receipt
                            .as_ref()
                            .map(|receipt| self.hint(receipt.clone())),
                    )
                    .children(sieve.diff.as_ref().map(|diff| {
                        column()
                            .child(self.heading(self.text("当前远端脚本", "Current remote script")))
                            .child(self.hint(diff.active_script_name.clone().unwrap_or_else(
                                || self.text("无激活脚本", "No active script").to_owned(),
                            )))
                            .children(
                                diff.active_script
                                    .as_ref()
                                    .map(|script| div().child(script.clone())),
                            )
                    }))
                    .children(compile.map(|compiled| {
                        column()
                            .child(self.heading(self.text("本地编译预览", "Local compile preview")))
                            .child(self.hint(format!(
                                "{} · {}",
                                self.text("可部署规则数", "Deployable rules"),
                                compiled.rule_count
                            )))
                            .children((!compiled.local_only_rules.is_empty()).then(|| {
                                self.hint(format!(
                                    "{} · {}",
                                    self.text("仅本地规则", "Local-only rules"),
                                    compiled.local_only_rules.join(", ")
                                ))
                            }))
                            .child(div().child(compiled.script.clone()))
                    }))
                    .children(
                        sieve
                            .scripts
                            .iter()
                            .enumerate()
                            .map(|(index, (script, active))| {
                                self.render_sieve_version(index, script, *active, writable, cx)
                            }),
                    ),
            )
            .child(self.render_sieve_outbound(writable, cx))
    }

    fn render_sieve_version(
        &self,
        index: usize,
        script: &str,
        active: bool,
        writable: bool,
        cx: &Context<Self>,
    ) -> gpui_kit::Stateful<Div> {
        let name = script.to_owned();
        let target = ToolTarget::new(ToolObject::SieveScript, script, self.rule.account.clone());
        let scope = ToolRowScope {
            trigger: target.clone(),
            selected: active.then_some(target).into_iter().collect(),
        };
        row_target::anchor(row(), &scope)
            .child(self.hint(script.to_owned()))
            .child(self.button(
                ("sieve-restore", index),
                if active {
                    self.text("已激活", "Active")
                } else {
                    self.text("激活此版本", "Activate this version")
                },
                false,
                writable && self.rule.sieve.remote_checked && !active,
                move |this, w, cx| this.restore_sieve(name.clone(), w, cx),
                cx,
            ))
    }

    fn render_sieve_outbound(&self, writable: bool, cx: &Context<Self>) -> Div {
        let sieve = &self.rule.sieve;
        self.card()
            .child(self.heading(self.text("外发设置", "Outbound settings")))
            .child(
                row()
                    .child(self.button(
                        "sieve-forward-add",
                        self.text("添加转发目标", "Add forwarding target"),
                        false,
                        writable,
                        Self::add_forward,
                        cx,
                    ))
                    .child(
                        self.button(
                            "sieve-vacation",
                            self.text(
                                "向选中邮件发送假期回复",
                                "Send vacation reply to selected mail",
                            ),
                            false,
                            writable
                                && preview_message(self.snapshot.selected_message_id.as_deref())
                                    .is_some(),
                            Self::vacation_once,
                            cx,
                        ),
                    ),
            )
            .children(sieve.forwards.iter().map(|target| {
                let id = target.id.clone();
                row()
                    .child(self.hint(format!("{} · {}", target.address, target.status)))
                    .child(self.button(
                        format!("sieve-forward-delete-{}", id.clone()),
                        self.text("移除", "Remove"),
                        false,
                        writable,
                        move |this, w, cx| this.remove_forward(id.clone(), w, cx),
                        cx,
                    ))
            }))
    }
}

//! `ManageSieve` 编译、比较、远端激活及转发设置。

mod render;

use gpui_kit::{Context, Window};
use mailbox_service::{
    dtos::{
        ForwardTargetDeleteRequestDto, ForwardTargetDto, ForwardTargetListRequestDto,
        ForwardTargetUpsertRequestDto, SieveCompileDto, SieveCompileRequestDto,
        SieveDeployRequestDto, SieveDeploySnapshotDto, SieveDiffDto, SieveRestoreRequestDto,
        VacationReplySendRequestDto,
    },
    rules::{
        forward_target_delete, forward_target_list, forward_target_upsert, sieve_compile,
        sieve_deploy, sieve_diff, sieve_list_scripts, sieve_restore, vacation_reply_send,
    },
};

use super::{
    WorkspacesView,
    logic::preview_message,
    widgets::{FieldSpec, optional},
};

#[derive(Default)]
pub(super) struct SieveState {
    compiled: Option<SieveCompileDto>,
    diff: Option<SieveDiffDto>,
    scripts: Vec<(String, bool)>,
    forwards: Vec<ForwardTargetDto>,
    remote_checked: bool,
    receipt: Option<String>,
}

impl SieveState {
    pub(super) fn invalidate(&mut self) {
        self.compiled = None;
        self.diff = None;
    }
}

#[cfg(feature = "ui-harness")]
impl WorkspacesView {
    pub(in crate::views) fn contract_rules_loaded(&self) -> bool {
        self.idle() && self.rule.account.is_some()
    }

    pub(in crate::views) fn contract_load_sieve(
        &mut self,
        remote: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.rule.show_sieve = true;
        self.load_sieve(remote, w, cx);
    }

    pub(in crate::views) fn contract_sieve_compiled(&self) -> bool {
        self.idle()
            && self
                .rule
                .sieve
                .compiled
                .as_ref()
                .is_some_and(|preview| !preview.script.is_empty())
    }

    pub(in crate::views) fn contract_sieve_denied(&self) -> bool {
        self.contract_sieve_compiled()
            && self.list_error.is_some()
            && !self.rule.sieve.remote_checked
            && self.rule.sieve.diff.is_none()
    }
}

impl WorkspacesView {
    pub(super) fn load_sieve(&mut self, remote: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(account) = self.account(self.rule.account.as_deref()) else {
            return;
        };
        let id = account.account_id.clone();
        if remote {
            self.rule.sieve.diff = None;
            self.rule.sieve.remote_checked = false;
            self.read(
                async move {
                    let scripts = sieve_list_scripts(SieveCompileRequestDto {
                        account_id: id.clone(),
                    })
                    .await
                    .map(|scripts| {
                        scripts
                            .into_iter()
                            .map(|script| (script.name, script.active))
                            .collect()
                    });
                    let diff = sieve_diff(SieveCompileRequestDto { account_id: id }).await;
                    Ok((scripts, diff))
                },
                |this, (scripts, diff), _, cx| {
                    match scripts {
                        Ok(scripts) => {
                            this.rule.sieve.scripts = scripts;
                            this.rule.sieve.remote_checked = true;
                        }
                        Err(error) => this.report_list_error(error, cx),
                    }
                    match diff {
                        Ok(diff) => this.rule.sieve.diff = Some(diff),
                        Err(error) => this.report_list_error(error, cx),
                    }
                },
                window,
                cx,
            );
        } else {
            self.read_blocking(
                move || {
                    let forwards = forward_target_list(ForwardTargetListRequestDto {
                        account_id: id.clone(),
                    })?;
                    let compiled = sieve_compile(SieveCompileRequestDto { account_id: id });
                    Ok((compiled, forwards))
                },
                |this, (compiled, forwards), _, cx| {
                    this.rule.sieve.forwards = forwards;
                    match compiled {
                        Ok(compiled) => this.rule.sieve.compiled = Some(compiled),
                        Err(error) => this.report_list_error(error, cx),
                    }
                },
                window,
                cx,
            );
        }
    }

    fn deploy_sieve(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(account) = self.account(self.rule.account.as_deref()) else {
            return;
        };
        let id = account.account_id.clone();
        let scope = format!("{} · {}", account.email, self.text(
            "将激活远端 Mailbox 规则。脚本可能重定向邮件或更改投递位置。",
            "Activate the remote Mailbox rules. They may redirect mail or change its delivery folder."));
        let Some(diff) = &self.rule.sieve.diff else {
            return;
        };
        let previous = diff.active_script_name.clone();
        let proposed = diff.proposed.script.clone();
        self.form(
            self.text("部署 Sieve", "Deploy Sieve"),
            scope,
            self.text("确认部署", "Deploy script"),
            vec![],
            move |this, _, w, cx| {
                if !this.account_write(&id) {
                    return;
                }
                let request = SieveDeployRequestDto {
                    account_id: id.clone(),
                    sieve_host: String::new(),
                    sieve_port: None,
                    username: String::new(),
                    script_name: None,
                    snapshot: Some(SieveDeploySnapshotDto {
                        active_script_name: previous.clone(),
                        proposed_script: proposed.clone(),
                    }),
                };
                this.run(
                    sieve_deploy(request),
                    |this, result, w, cx| {
                        let receipt = format!(
                            "{:?} · {} · {} → {}",
                            result.status,
                            result.script_name,
                            result.previous_active.as_deref().unwrap_or("—"),
                            result.active.as_deref().unwrap_or("—")
                        );
                        this.rule.sieve.receipt = Some(receipt.clone());
                        this.close_dialog(w, cx);
                        this.tell(receipt, !result.deployed, cx);
                        this.load_sieve(true, w, cx);
                    },
                    w,
                    cx,
                );
            },
            window,
            cx,
        );
    }

    fn restore_sieve(&mut self, script: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(account) = self.account(self.rule.account.as_deref()) else {
            return;
        };
        let id = account.account_id.clone();
        let active = self
            .rule
            .sieve
            .scripts
            .iter()
            .find(|(_, active)| *active)
            .map(|(name, _)| name.clone());
        let scope = format!(
            "{} · {} → {script}",
            account.email,
            active.as_deref().unwrap_or("—")
        );
        self.form(
            self.text("回滚 Sieve", "Restore Sieve"),
            scope,
            self.text("确认激活该版本", "Activate this version"),
            vec![],
            move |this, _, w, cx| {
                if !this.account_write(&id) {
                    return;
                }
                let request = SieveRestoreRequestDto {
                    account_id: id.clone(),
                    expected_active: active.clone(),
                    target: script.clone(),
                };
                this.run(
                    sieve_restore(request),
                    |this, result, w, cx| {
                        let receipt = format!(
                            "{:?} · {} → {}",
                            result.status,
                            result.previous_active.as_deref().unwrap_or("—"),
                            result.active.as_deref().unwrap_or("—")
                        );
                        this.rule.sieve.receipt = Some(receipt.clone());
                        let failed = result.active.as_ref() != Some(&result.script_name);
                        this.close_dialog(w, cx);
                        this.tell(receipt, failed, cx);
                        this.load_sieve(true, w, cx);
                    },
                    w,
                    cx,
                );
            },
            window,
            cx,
        );
    }

    fn add_forward(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.rule.account.clone() else {
            return;
        };
        self.form(
            self.text("添加转发目标", "Add forwarding target"),
            self.text(
                "请确认该外部地址。规则引用此目标时可以对外发送邮件。",
                "Confirm this external address. Rules using this target may send mail externally.",
            ),
            self.text("确认转发目标", "Confirm forwarding target"),
            vec![FieldSpec::line(self.text("目标邮箱", "Target address"), "")],
            move |this, values, w, cx| {
                if !this.account_write(&id) {
                    return;
                }
                let Some(address) = optional(&values[0]).filter(|address| address.contains('@'))
                else {
                    this.tell(
                        this.text("请输入有效地址", "Enter a valid address"),
                        true,
                        cx,
                    );
                    return;
                };
                let request = ForwardTargetUpsertRequestDto {
                    id: None,
                    account_id: id.clone(),
                    address,
                    status: "verified".to_owned(),
                    keep_copy: true,
                };
                this.blocking(
                    move || forward_target_upsert(request),
                    |this, target, w, cx| {
                        this.rule.sieve.forwards.retain(|item| item.id != target.id);
                        this.rule.sieve.forwards.push(target);
                        this.done(
                            this.text("转发目标已保存", "Forwarding target saved"),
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

    fn remove_forward(&mut self, target: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(account) = self.rule.account.as_deref() else {
            return;
        };
        if !self.account_write(account) {
            return;
        }
        let request = ForwardTargetDeleteRequestDto { id: target.clone() };
        self.blocking(
            move || forward_target_delete(request),
            move |this, deleted, _, cx| {
                if deleted {
                    this.rule.sieve.forwards.retain(|item| item.id != target);
                    this.tell(
                        this.text("转发目标已移除", "Forwarding target removed"),
                        false,
                        cx,
                    );
                }
            },
            window,
            cx,
        );
    }

    fn vacation_once(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.rule.account.clone() else {
            return;
        };
        let Some(message_id) =
            preview_message(self.snapshot.selected_message_id.as_deref()).map(str::to_owned)
        else {
            return;
        };
        self.form(self.text("对选中邮件发送假期回复", "Send a vacation reply to selected mail"),
            self.text("本次操作会向原发件人发送邮件。服务端会检查自动回复去重和抑制条件。",
                "This sends mail to the original sender, subject to duplicate and auto-reply suppression checks."),
            self.text("确认并发送回复", "Confirm and send reply"),
            vec![FieldSpec::area(self.text("假期回复正文", "Vacation reply body"), "")],
            move |this, values, w, cx| {
                if !this.account_write(&id) || this.snapshot.selected_message_id.as_ref() != Some(&message_id) { return; }
                let Some(vacation_body) = optional(&values[0]) else {
                    this.tell(this.text("请输入回复正文", "Enter reply text"), true, cx);
                    return;
                };
                let request = VacationReplySendRequestDto {
                    account_id: id.clone(), message_id: message_id.clone(), vacation_body,
                    active: true, now_epoch_secs: chrono::Utc::now().timestamp(), dedup_window_secs: None,
                };
                this.run(vacation_reply_send(request), |this, receipt, w, cx| {
                    let text = if receipt.sent { this.text("假期回复已发送", "Vacation reply sent") }
                        else { this.text("服务判定无需发送", "Service skipped the reply") };
                    this.done(text, w, cx);
                }, w, cx);
            }, window, cx);
    }
}

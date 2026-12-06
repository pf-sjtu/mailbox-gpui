//! 原生夹具中的离线交互合约。测试等待真实窗口和本地服务回写。

use super::{
    SettingsTab, Shell, WorkspaceRoute, compose_actions::SendMode, operations::Operation,
    reader::MailSelection,
};
use crate::{
    actions::Command,
    state::{MailScope, QuickFilter},
};
use gpui_kit::{AnyWindowHandle, AsyncApp, BackgroundExecutor, Context, Entity, Window};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Eq, PartialEq)]
pub(crate) enum Contract {
    MailWrites,
    ComposeRecovery,
    AccountSetup,
    RuleAndCleanup,
}

impl Contract {
    pub(crate) fn from_scenario(id: &str) -> Option<(&'static str, Self)> {
        [
            ("contract-mail-writes", Self::MailWrites),
            ("contract-compose-recovery", Self::ComposeRecovery),
            ("contract-account-setup", Self::AccountSetup),
            ("contract-rule-and-cleanup", Self::RuleAndCleanup),
        ]
        .into_iter()
        .find(|(name, _)| *name == id)
    }
}

pub(crate) struct Fixture {
    window: AnyWindowHandle,
    shell: Entity<Shell>,
    timer: BackgroundExecutor,
}

pub(super) type Result<T = ()> = std::result::Result<T, String>;

impl Fixture {
    pub(crate) fn new(window: AnyWindowHandle, shell: Entity<Shell>, cx: &AsyncApp) -> Self {
        Self {
            window,
            shell,
            timer: cx.background_executor().clone(),
        }
    }

    pub(super) fn update<T>(
        &self,
        cx: &mut AsyncApp,
        step: impl FnOnce(&mut Shell, &mut Window, &mut Context<Shell>) -> T,
    ) -> Result<T> {
        cx.update(|cx| {
            self.window.update(cx, |_, w, cx| {
                self.shell.update(cx, |shell, cx| step(shell, w, cx))
            })
        })
        .map_err(|error| error.to_string())
    }

    pub(super) async fn wait(
        &self,
        cx: &mut AsyncApp,
        reason: &str,
        predicate: impl Fn(&Shell, &mut Context<Shell>) -> bool,
    ) -> Result {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            if self.update(cx, |shell, _, cx| predicate(shell, cx))? {
                return Ok(());
            }
            if Instant::now() >= deadline {
                return Err(reason.to_owned());
            }
            self.timer.timer(Duration::from_millis(30)).await;
        }
    }

    pub(crate) async fn exercise(&self, contract: Contract, cx: &mut AsyncApp) -> Result {
        self.wait(cx, "合成收件箱没有就绪", |shell, _| {
            !shell.locked && !shell.list_pending && shell.state.messages.len() == 60
        })
        .await?;
        match contract {
            Contract::MailWrites => self.mail_writes(cx).await,
            Contract::ComposeRecovery => self.compose_recovery(cx).await,
            Contract::AccountSetup => self.account_setup(cx).await,
            Contract::RuleAndCleanup => self.rule_and_cleanup(cx).await,
        }
    }

    async fn mail_writes(&self, cx: &mut AsyncApp) -> Result {
        let mail = self.update(cx, |shell, w, cx| {
            let row = shell
                .state
                .messages
                .iter()
                .find(|row| !row.seen && !row.flagged)
                .unwrap();
            let mail = MailSelection::from(row);
            shell.state.checked.insert(mail.id.clone());
            let mut candidates = shell.candidates(true);
            let mut missing = candidates[0].clone();
            missing.id = uuid::Uuid::nil().to_string();
            "Missing fixture message".clone_into(&mut missing.subject);
            candidates.push(missing);
            shell.operate(Operation::Read(true), candidates, w, cx);
            mail
        })?;
        let id = &mail.id;
        self.wait(
            cx,
            "批量标读未保留逐项成功和失败",
            |shell, _| {
                shell.contract_feedback(1, 1)
                    && !shell.state.checked.contains(id)
                    && shell
                        .state
                        .messages
                        .iter()
                        .any(|row| row.message_id == *id && row.seen)
            },
        )
        .await?;
        self.update(cx, |shell, w, cx| shell.contract_undo(w, cx))?;
        self.wait(cx, "撤销没有恢复未读", |shell, _| {
            shell.contract_feedback(0, 0)
                && shell
                    .state
                    .messages
                    .iter()
                    .any(|row| row.message_id == *id && !row.seen)
        })
        .await?;

        self.update(cx, |shell, w, cx| {
            shell.operate(Operation::Star(true), vec![mail.clone()], w, cx);
        })?;
        self.wait(cx, "星标未写回列表", |shell, _| {
            shell
                .state
                .messages
                .iter()
                .any(|row| row.message_id == *id && row.flagged)
        })
        .await?;
        self.update(cx, |shell, w, cx| shell.contract_undo(w, cx))?;
        self.wait(cx, "撤销星标后列表未恢复", |shell, _| {
            shell
                .state
                .messages
                .iter()
                .any(|row| row.message_id == *id && !row.flagged)
        })
        .await?;

        self.update(cx, |shell, w, cx| {
            shell.operate(Operation::Archive, vec![mail.clone()], w, cx);
        })?;
        self.wait(cx, "归档未从收件列表移除邮件", |shell, _| {
            shell.harness_move_counts() == [(0, 1, 0, 0)]
                && !shell.state.messages.iter().any(|row| row.message_id == *id)
        })
        .await?;
        self.update(cx, |shell, w, cx| shell.contract_undo_move(w, cx))?;
        self.wait(cx, "撤销归档未恢复邮件", |shell, _| {
            shell
                .state
                .messages
                .iter()
                .any(|row| row.message_id == *id && row.folder_id == mail.folder_id)
        })
        .await?;

        self.update(cx, |shell, w, cx| {
            shell.scope(MailScope::Outbox, "", QuickFilter::All, w, cx);
        })?;
        self.wait(
            cx,
            "发件箱未载入此账户的离线写回",
            |shell, _| {
                shell.query.scope == MailScope::Outbox
                    && !shell.list_pending
                    && shell.list_error.is_none()
                    && shell
                        .outbox
                        .iter()
                        .any(|row| row.account == mail.account_id)
            },
        )
        .await
    }

    async fn compose_recovery(&self, cx: &mut AsyncApp) -> Result {
        let (session, account) = self.update(cx, |shell, w, cx| {
            shell.new_mail(Command::ComposeNew, w, cx);
            shell.send_draft(SendMode::Now, w, cx);
            assert!(shell.composer.notice.is_some(), "空收件人没有反馈");
            assert!(!shell.composer.sending);
            shell.composer.to.update(cx, |input, cx| {
                input.set_value("recipient@fixture.invalid", w, cx);
            });
            shell.composer.subject.update(cx, |input, cx| {
                input.set_value("Offline draft recovery", w, cx);
            });
            shell.composer.body.update(cx, |input, cx| {
                input.set_value("Keep this draft body", w, cx);
            });
            shell.compose_changed(w, cx);
            shell.composer.notice = None;
            let account = shell
                .composer
                .account
                .replace(uuid::Uuid::nil().to_string())
                .unwrap();
            shell.send_draft(SendMode::Now, w, cx);
            (shell.composer.session, account)
        })?;
        self.wait(cx, "发信失败后未释放编辑器", |shell, _| {
            shell.composer.session == session
                && shell.has_editor()
                && !shell.composer.sending
                && shell.composer.notice.is_some()
        })
        .await?;
        self.update(cx, |shell, w, cx| {
            assert_eq!(
                shell.composer.subject.read(cx).value().as_ref(),
                "Offline draft recovery"
            );
            assert_eq!(
                shell.composer.body.read(cx).value().as_ref(),
                "Keep this draft body"
            );
            shell.composer.notice = None;
            shell.navigate(WorkspaceRoute::Tasks, w, cx);
            shell.switch_draft_save(w, cx);
        })?;
        self.wait(cx, "切换失败后未留在撰写会话", |shell, _| {
            shell.composer.session == session
                && shell.has_editor()
                && shell.composer.next.is_some()
                && !shell.composer.saving
                && shell.composer.notice.is_some()
                && shell.route == WorkspaceRoute::Mail
        })
        .await?;
        self.update(cx, |shell, w, cx| {
            shell.composer.account = Some(account.clone());
            shell.save_draft(w, cx);
        })?;
        self.wait(
            cx,
            "重试保存成功后未完成原来的切换",
            |shell, _| {
                shell.route == WorkspaceRoute::Tasks
                    && shell.compose_is_minimized()
                    && shell.composer.draft.is_some()
                    && !shell.composer.dirty
                    && shell.composer.next.is_none()
            },
        )
        .await?;

        let epoch = chrono::Utc::now().timestamp() + 86_400;
        self.update(cx, |shell, w, cx| {
            shell.navigate(WorkspaceRoute::Mail, w, cx);
            shell.send_draft(SendMode::At(epoch), w, cx);
        })?;
        self.wait(
            cx,
            "定时入队未关闭已保存的编辑器",
            |shell, _| !shell.has_editor(),
        )
        .await?;
        self.update(cx, |shell, w, cx| {
            shell.scope(MailScope::Outbox, "", QuickFilter::All, w, cx);
        })?;
        self.wait(cx, "发件箱未读回定时入队的草稿", |shell, _| {
            !shell.list_pending
                && shell.list_error.is_none()
                && shell.outbox.iter().any(|row| {
                    row.account == account
                        && row.epoch == epoch
                        && row.status == "pending"
                        && row.subject.as_deref() == Some("Offline draft recovery")
                })
        })
        .await
    }

    async fn account_setup(&self, cx: &mut AsyncApp) -> Result {
        self.update(cx, |shell, w, cx| {
            shell.navigate(WorkspaceRoute::Settings(SettingsTab::Accounts), w, cx);
            shell
                .settings_view
                .update(cx, |view, cx| view.contract_start_wizard(w, cx));
        })?;
        self.wait(
            cx,
            "账户向导未显示离线请求失败",
            |shell, cx| shell.settings_view.read(cx).contract_discovery_failed(),
        )
        .await?;
        self.update(cx, |shell, w, cx| {
            shell
                .settings_view
                .update(cx, |view, cx| view.contract_finish_wizard(w, cx));
        })?;
        self.wait(
            cx,
            "离线准备不应创建或丢失账户",
            |shell, cx| {
                shell.state.accounts.len() == 5
                    && shell.settings_view.read(cx).contract_prepare_failed()
            },
        )
        .await
    }

    async fn rule_and_cleanup(&self, cx: &mut AsyncApp) -> Result {
        self.update(cx, |shell, w, cx| {
            shell.navigate(WorkspaceRoute::Rules, w, cx);
        })?;
        self.wait(cx, "本地规则未就绪", |shell, cx| {
            shell.workspaces_view.read(cx).contract_rules_loaded()
        })
        .await?;
        self.update(cx, |shell, w, cx| {
            shell
                .workspaces_view
                .update(cx, |view, cx| view.contract_load_sieve(false, w, cx));
        })?;
        self.wait(cx, "Sieve 未生成本地预览", |shell, cx| {
            shell.workspaces_view.read(cx).contract_sieve_compiled()
        })
        .await?;
        self.update(cx, |shell, w, cx| {
            shell
                .workspaces_view
                .update(cx, |view, cx| view.contract_load_sieve(true, w, cx));
        })?;
        self.wait(
            cx,
            "离线读取不应覆盖已生成的 Sieve 预览",
            |shell, cx| shell.workspaces_view.read(cx).contract_sieve_denied(),
        )
        .await?;

        self.update(cx, |shell, w, cx| {
            shell.navigate(WorkspaceRoute::AiCenter, w, cx);
        })?;
        self.wait(cx, "AI 工作区仍在加载", |shell, cx| {
            shell.workspaces_view.read(cx).contract_idle()
        })
        .await?;
        self.update(cx, |shell, w, cx| {
            shell
                .workspaces_view
                .update(cx, |view, cx| view.contract_load_cleanup(w, cx));
        })?;
        self.wait(
            cx,
            "AI 清理没有读到已有摘要候选",
            |shell, cx| shell.workspaces_view.read(cx).contract_cleanup_counts(1, 0),
        )
        .await?;
        self.update(cx, |shell, w, cx| {
            shell
                .workspaces_view
                .update(cx, |view, cx| view.contract_skip_cleanup(w, cx));
        })?;
        self.wait(cx, "跳过候选没有进入撤销队列", |shell, cx| {
            shell.workspaces_view.read(cx).contract_cleanup_counts(0, 1)
        })
        .await?;
        self.update(cx, |shell, w, cx| {
            shell
                .workspaces_view
                .update(cx, |view, cx| view.contract_undo_cleanup(w, cx));
        })?;
        self.wait(cx, "撤销跳过后候选没有恢复", |shell, cx| {
            shell.workspaces_view.read(cx).contract_cleanup_counts(1, 0)
        })
        .await?;
        self.update(cx, |shell, w, cx| {
            shell
                .workspaces_view
                .update(cx, |view, cx| view.contract_keep_cleanup(w, cx));
        })?;
        self.wait(cx, "保留候选没有进入撤销队列", |shell, cx| {
            shell.workspaces_view.read(cx).contract_cleanup_counts(0, 1)
        })
        .await?;
        self.update(cx, |shell, w, cx| {
            shell
                .workspaces_view
                .update(cx, |view, cx| view.contract_undo_cleanup(w, cx));
        })?;
        self.wait(cx, "撤销保留没有恢复候选", |shell, cx| {
            shell.workspaces_view.read(cx).contract_cleanup_counts(1, 0)
        })
        .await
    }
}

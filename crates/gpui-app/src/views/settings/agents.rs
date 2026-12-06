use super::{
    SettingsView,
    widgets::{TaskKind, column, row},
};
use crate::theme::{FONT_SIZES, RADII, SPACING};
use gpui_kit::{
    ClipboardItem, Context, Div, IntoElement, ParentElement, Styled, Window, div,
    prelude::FluentBuilder as _, px, rgb,
};
use mailbox_service::agent_api::{
    self,
    skills::{self, SkillManager, SkillStatus, SkillTarget},
};
use std::path::PathBuf;

const ENDPOINT: &str = "agents-endpoint";
const SKILLS: &str = "agents-skills";
const LOAD: &str = "agents-load";
const DIRECTORY: &str = "agents-directory";

#[derive(Default)]
pub(super) struct Agents {
    snapshot: Option<Snapshot>,
}

struct Snapshot {
    enabled: bool,
    port: Option<u16>,
    cli_path: PathBuf,
    cli_exists: bool,
    targets: Vec<SkillTarget>,
}

impl Snapshot {
    fn load() -> Result<Self, String> {
        let (enabled, port) = agent_api::status();
        let cli_path = agent_api::cli_path();
        let cli_exists = cli_path.is_file();
        let targets = SkillManager::current()?.targets();
        Ok(Self {
            enabled,
            port,
            cli_path,
            cli_exists,
            targets,
        })
    }
}

impl SettingsView {
    pub(super) fn agents_page(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        if self.form.agents.snapshot.is_none() && !self.jobs.contains_key(LOAD) {
            self.agent_job(LOAD, TaskKind::Read, || Ok(()), window, cx);
        }
        let Some(snapshot) = self.form.agents.snapshot.as_ref() else {
            return self.unavailable(
                LOAD,
                self.button(
                    "agent-load-retry",
                    self.agent_text("agent.refresh"),
                    false,
                    |this, window, cx| this.agent_job(LOAD, TaskKind::Read, || Ok(()), window, cx),
                    cx,
                ),
            );
        };
        let endpoint = self.endpoint_card(snapshot, cx);
        let skills = self.skills_card(snapshot, cx);
        let action = self.button(
            "agent-directory-add",
            self.agent_text("agent.add"),
            false,
            |this, window, cx| {
                let path = PathBuf::from(this.value(DIRECTORY, cx).trim());
                this.agent_job(
                    SKILLS,
                    TaskKind::Save,
                    move || skills::set_custom(&path, true),
                    window,
                    cx,
                );
            },
            cx,
        );
        #[cfg(feature = "ui-harness")]
        let action = crate::harness::control_target("agent-directory-add", action);
        let extra = self.field_with_action(
            DIRECTORY,
            self.agent_text("agent.directory"),
            action.into_any_element(),
            window,
            cx,
        );
        column()
            .child(endpoint)
            .child(skills.child(extra))
            .child(self.audit_card())
    }

    fn agent_text(&self, key: &str) -> &'static str {
        self.snapshot.i18n.get(key).unwrap_or("")
    }

    fn agent_job(
        &mut self,
        key: &'static str,
        kind: TaskKind,
        action: impl FnOnce() -> Result<(), String> + Send + 'static,
        window: &Window,
        cx: &Context<Self>,
    ) {
        let failure = self.agent_text("agent.failed");
        let shared = self.agent_text("agent.remove_shared");
        let exists = self.agent_text("agent.conflict");
        self.blocking(
            key,
            kind,
            move || {
                let result = action().map_err(|error| {
                    if error.contains("SKILL_SHARED_SOURCE") {
                        shared.to_owned()
                    } else if error == "SKILL_CONFLICT" {
                        exists.to_owned()
                    } else {
                        failure.to_owned()
                    }
                });
                Ok((Snapshot::load().map_err(|_| failure.to_owned())?, result))
            },
            window,
            cx,
            move |this, (snapshot, result), _, cx| {
                this.form.agents.snapshot = Some(snapshot);
                if let Err(error) = result {
                    this.fail(key, error, cx);
                }
            },
        );
    }

    fn endpoint_card(&self, snapshot: &Snapshot, cx: &Context<Self>) -> Div {
        let enabled = snapshot.enabled;
        let available = snapshot.port.is_some();
        let loading = self.busy(ENDPOINT);
        let cli = snapshot.cli_path.display().to_string();
        let status = snapshot.port.map_or_else(
            || {
                self.agent_text(if enabled {
                    "agent.not_listening"
                } else {
                    "agent.off"
                })
                .to_owned()
            },
            |port| format!("{} 127.0.0.1:{port}", self.agent_text("agent.listening")),
        );
        let controls = div()
            .flex()
            .flex_col()
            .gap(px(SPACING[2]))
            .child(self.hint(status))
            .child(
                row()
                    .when(!loading, |controls| {
                        controls.child(self.button(
                            "agent-toggle",
                            self.agent_text(if enabled {
                                "agent.disable"
                            } else {
                                "agent.enable"
                            }),
                            !enabled,
                            move |this, window, cx| {
                                this.agent_job(
                                    ENDPOINT,
                                    TaskKind::Save,
                                    move || agent_api::set_enabled(!enabled),
                                    window,
                                    cx,
                                );
                            },
                            cx,
                        ))
                    })
                    .when(available && !loading, |controls| {
                        controls.child(self.button(
                            "agent-rotate",
                            self.agent_text("agent.rotate"),
                            false,
                            |this, window, cx| {
                                this.agent_job(
                                    ENDPOINT,
                                    TaskKind::Action,
                                    agent_api::rotate_token,
                                    window,
                                    cx,
                                );
                            },
                            cx,
                        ))
                    }),
            )
            .child(self.hint(self.agent_text("agent.cli")))
            .child(self.hint(cli.clone()))
            .when(!snapshot.cli_exists, |controls| {
                controls.child(self.hint(self.agent_text("agent.cli_missing")))
            })
            .child(
                row()
                    .child(self.button(
                        "agent-copy-cli",
                        self.agent_text("agent.copy_path"),
                        false,
                        {
                            let cli = cli.clone();
                            move |_, _, cx| {
                                cx.write_to_clipboard(ClipboardItem::new_string(cli.clone()));
                            }
                        },
                        cx,
                    ))
                    .child(self.button(
                        "agent-copy-prompt",
                        self.agent_text("agent.copy_prompt"),
                        false,
                        move |this, _, cx| {
                            let prompt = this.agent_text("agent.prompt").replace("{path}", &cli);
                            cx.write_to_clipboard(ClipboardItem::new_string(prompt));
                        },
                        cx,
                    )),
            );
        self.setting_card(
            ENDPOINT,
            self.agent_text("agent.endpoint"),
            self.agent_text("agent.endpoint_help"),
            controls,
        )
    }

    fn skills_card(&self, snapshot: &Snapshot, cx: &Context<Self>) -> Div {
        let controls = column()
            .child(
                row()
                    .when(
                        snapshot.cli_exists && !snapshot.targets.is_empty() && !self.busy(SKILLS),
                        |controls| {
                            controls.child(self.button(
                                "agent-install-all",
                                self.agent_text("agent.install_all"),
                                false,
                                |this, window, cx| {
                                    this.agent_job(
                                        SKILLS,
                                        TaskKind::Action,
                                        || {
                                            let manager = SkillManager::current()?;
                                            let results = manager.install_all();
                                            if results.iter().any(|(_, result)| result.is_err()) {
                                                return Err("SKILL_CONFLICT".into());
                                            }
                                            Ok(())
                                        },
                                        window,
                                        cx,
                                    );
                                },
                                cx,
                            ))
                        },
                    )
                    .child(self.button(
                        "agent-refresh",
                        self.agent_text("agent.refresh"),
                        false,
                        |this, window, cx| {
                            this.agent_job(LOAD, TaskKind::Read, || Ok(()), window, cx);
                        },
                        cx,
                    )),
            )
            .when(snapshot.targets.is_empty(), |controls| {
                controls.child(self.hint(self.agent_text("agent.no_targets")))
            })
            .children(
                snapshot
                    .targets
                    .iter()
                    .enumerate()
                    .map(|(index, target)| self.skill_row(index, target, snapshot.cli_exists, cx)),
            );
        self.setting_card(
            SKILLS,
            self.agent_text("agent.skills"),
            self.agent_text("agent.skills_help"),
            controls,
        )
    }

    #[allow(
        clippy::too_many_lines,
        reason = "同一技能行的状态与动作按视觉顺序声明"
    )]
    fn skill_row(
        &self,
        index: usize,
        target: &SkillTarget,
        cli_exists: bool,
        cx: &Context<Self>,
    ) -> Div {
        let name = if target.custom {
            self.agent_text("agent.custom")
        } else {
            &target.name
        };
        let label = self.agent_text(match target.status {
            SkillStatus::Absent => "agent.absent",
            SkillStatus::Installed => "agent.installed",
            SkillStatus::Update => "agent.update",
            SkillStatus::Conflict => "agent.conflict",
        });
        let status = target.shared_with.as_ref().map_or_else(
            || label.to_owned(),
            |name| {
                format!(
                    "{label} · {}",
                    self.agent_text("agent.shared").replace("{name}", name)
                )
            },
        );
        let actions = row()
            .when(
                target.shared_with.is_none()
                    && target.status != SkillStatus::Conflict
                    && !self.busy(SKILLS),
                |actions| {
                    actions
                        .when(
                            cli_exists && target.status != SkillStatus::Installed,
                            |actions| {
                                let path = target.path.clone();
                                actions.child(self.button(
                                    ("agent-install", index),
                                    self.agent_text(if target.status == SkillStatus::Update {
                                        "agent.update_action"
                                    } else {
                                        "agent.install"
                                    }),
                                    false,
                                    move |this, window, cx| {
                                        let path = path.clone();
                                        this.agent_job(
                                            SKILLS,
                                            TaskKind::Action,
                                            move || {
                                                SkillManager::current()?
                                                    .install(&path)
                                                    .map_err(|error| error.to_string())
                                            },
                                            window,
                                            cx,
                                        );
                                    },
                                    cx,
                                ))
                            },
                        )
                        .when(target.status != SkillStatus::Absent, |actions| {
                            let path = target.path.clone();
                            actions.child(self.button(
                                ("agent-uninstall", index),
                                self.agent_text("agent.uninstall"),
                                false,
                                move |this, window, cx| {
                                    let path = path.clone();
                                    this.agent_job(
                                        SKILLS,
                                        TaskKind::Action,
                                        move || {
                                            SkillManager::current()?
                                                .uninstall(&path)
                                                .map_err(|error| error.to_string())
                                        },
                                        window,
                                        cx,
                                    );
                                },
                                cx,
                            ))
                        })
                },
            )
            .when(target.custom, |actions| {
                let path = target.path.clone();
                actions.child(self.button(
                    ("agent-remove-dir", index),
                    self.agent_text("agent.remove_dir"),
                    false,
                    move |this, window, cx| {
                        let path = path.clone();
                        this.agent_job(
                            SKILLS,
                            TaskKind::Save,
                            move || skills::set_custom(&path, false),
                            window,
                            cx,
                        );
                    },
                    cx,
                ))
            });
        div()
            .flex()
            .flex_col()
            .gap(px(SPACING[1]))
            .min_w_0()
            .rounded(px(RADII[1]))
            .border_1()
            .border_color(rgb(self.snapshot.theme.border_soft))
            .p(px(SPACING[3]))
            .child(
                row()
                    .justify_between()
                    .child(div().text_size(px(FONT_SIZES[3])).child(name.to_owned()))
                    .child(self.hint(status)),
            )
            .child(self.hint(target.path.display().to_string()))
            .child(actions)
    }

    fn audit_card(&self) -> Div {
        let rows = agent_api::audit();
        let controls = div()
            .flex()
            .flex_col()
            .gap(px(SPACING[1]))
            .when(rows.is_empty(), |controls| {
                controls.child(self.hint(self.agent_text("agent.audit_empty")))
            })
            .children(rows.into_iter().map(|entry| {
                let event = entry
                    .time
                    .with_timezone(&chrono::Local)
                    .format("%Y-%m-%d %H:%M:%S");
                let result = entry
                    .error_code
                    .unwrap_or_else(|| self.agent_text("agent.ok"));
                row()
                    .justify_between()
                    .child(self.hint(format!("{event} · {}", entry.method)))
                    .child(self.hint(result))
            }));
        self.setting_card("agents-audit", self.agent_text("agent.audit"), "", controls)
    }
}

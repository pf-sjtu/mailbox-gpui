mod confirm;

use super::{
    SettingsView,
    logic::matches_terms,
    widgets::{TaskKind, column, row},
};
use crate::views::{
    ui::{feedback, state_control, view_state},
    workspaces::row_target::{self, ToolObject, ToolRowScope, ToolTarget},
};
use gpui_kit::{Context, Div, IntoElement, ParentElement, StatefulInteractiveElement, Styled, div};
use mailbox_service::unsubscribe::UnsubscribeItemDto;

#[derive(Clone)]
pub(super) struct Link {
    key: String,
    domain: String,
    url: String,
}

impl SettingsView {
    pub(super) fn visible_unsubscribe_candidates(&self) -> bool {
        self.candidates().next().is_some()
    }

    fn candidate_failure(&self, empty: bool, cx: &Context<Self>) -> Div {
        let i18n = self.snapshot.i18n;
        let theme = self.snapshot.theme;
        let open = self.expanded.contains("unsub-diagnostic");
        let error = self.unsubscribe_diagnostic();
        let retry = empty.then(|| {
            self.button(
                "unsub-retry",
                i18n.text("native.b3.retryScan"),
                false,
                Self::start_scan,
                cx,
            )
            .into_any_element()
        });
        let diagnostic = error.map(|_| {
            self.button(
                "unsub-diagnostic",
                i18n.text(if open {
                    "native.b3.hideDiagnosticDetails"
                } else {
                    "native.b3.showDiagnosticDetails"
                }),
                false,
                |this, _, _| {
                    if !this.expanded.remove("unsub-diagnostic") {
                        this.expanded.insert("unsub-diagnostic");
                    }
                },
                cx,
            )
            .aria_expanded(open)
            .into_any_element()
        });
        view_state::failure(
            i18n.text("native.b3.couldntLoadUnsubscribeCandidates"),
            if empty {
                i18n.text("native.b3.noCandidatesAreAvailableYourMailRemainsAvailable")
            } else {
                self.local(
                    "仍可查看上次扫描的候选。",
                    "Previously loaded candidates are still available.",
                )
            },
            retry.into_iter().chain(diagnostic),
            theme,
        )
        .children(
            error
                .filter(|_| open)
                .map(|error| feedback::inline(feedback::Tone::Error, error.to_owned(), theme)),
        )
    }

    fn candidates(&self) -> impl Iterator<Item = (&UnsubscribeItemDto, Link)> + '_ {
        self.form
            .unsubscribe
            .scan
            .iter()
            .filter_map(|scan| scan.result.as_ref())
            .flat_map(|data| &data.items)
            .filter(|item| {
                matches_terms(
                    &self.form.unsubscribe.filter,
                    &[
                        &item.subject,
                        &item.service_name,
                        &item.from_address,
                        &item.domain,
                        &item.target_domain,
                    ],
                )
            })
            .filter_map(|item| link_for(item).map(|link| (item, link)))
    }

    #[expect(
        clippy::too_many_lines,
        reason = "视图按阅读顺序声明控件、状态和对应动作"
    )]
    pub(super) fn candidate_controls(&self, filter: Div, cx: &Context<Self>) -> Div {
        let count = self.form.unsubscribe.selection.len();
        let theme = self.snapshot.theme;
        let visible_candidates = self.candidates().count();
        let state = view_state::ListState::from_load(
            visible_candidates > 0,
            self.local_unsubscribe_running() || self.busy("unsub-resume"),
            self.unsubscribe_failed(),
        );
        if state == view_state::ListState::Failed {
            return self.candidate_failure(true, cx);
        }
        if state == view_state::ListState::Empty {
            let filtered = !self.form.unsubscribe.filter.is_empty();
            return view_state::empty(
                self.snapshot
                    .i18n
                    .text("native.b3.noUnsubscribeCandidatesHere"),
                if filtered {
                    self.snapshot
                        .i18n
                        .text("native.b3.noLinksMatchTheCurrentFilter")
                } else {
                    self.snapshot
                        .i18n
                        .text("native.b3.scanLocalMailToLookForUnsubscribeLinks")
                },
                if filtered {
                    self.button(
                        "unsub-clear-filter",
                        self.snapshot.i18n.text("native.b3.clearFilter"),
                        false,
                        |this, w, cx| {
                            this.set_field("unsub-filter", String::new(), w, cx);
                            this.form.unsubscribe.filter.clear();
                        },
                        cx,
                    )
                    .into_any_element()
                } else {
                    self.button(
                        "unsub-empty-scan",
                        self.snapshot.i18n.text("native.b3.scanMail"),
                        false,
                        Self::start_scan,
                        cx,
                    )
                    .into_any_element()
                },
                theme,
            );
        }
        if state == view_state::ListState::Loading {
            return self.hint(
                self.snapshot
                    .i18n
                    .text("native.b3.scanResultsWillAppearHere"),
            );
        }
        let filter_open = self.form.unsubscribe.filter_open;
        let filter_actions = row()
            .child(self.hint(format!(
                "{} · {visible_candidates}",
                self.local("退订候选", "Unsubscribe candidates")
            )))
            .child(
                self.button(
                    "unsub-filter-toggle",
                    self.snapshot.i18n.text(if filter_open {
                        "native.b3.hideFilters"
                    } else {
                        "native.b3.showFilters"
                    }),
                    false,
                    |this, _, _| {
                        this.form.unsubscribe.filter_open = !this.form.unsubscribe.filter_open;
                    },
                    cx,
                )
                .aria_expanded(filter_open),
            );
        let actions = row()
            .child(self.button(
                "unsub-all",
                self.local("全选", "Select all"),
                false,
                |this, _, cx| {
                    this.form.unsubscribe.selection =
                        this.candidates().map(|(_, link)| link.key).collect();
                    cx.notify();
                },
                cx,
            ))
            .child(self.button(
                "unsub-invert",
                self.local("反选", "Invert selection"),
                false,
                |this, _, cx| {
                    this.form.unsubscribe.selection = this
                        .candidates()
                        .map(|(_, link)| link.key)
                        .filter(|key| !this.form.unsubscribe.selection.contains(key))
                        .collect();
                    cx.notify();
                },
                cx,
            ))
            .children((count > 0 && !self.service.observe_only()).then(|| {
                self.button(
                    "unsub-open-batch",
                    format!("{} ({count})", self.local("打开所选…", "Open selected…")),
                    false,
                    |this, w, cx| {
                        let links = this
                            .candidates()
                            .map(|(_, link)| link)
                            .filter(|link| this.form.unsubscribe.selection.contains(&link.key))
                            .collect();
                        this.confirm_unsubscribe(links, w, cx);
                    },
                    cx,
                )
            }));
        let mut body = column()
            .children(
                self.unsubscribe_failed()
                    .then(|| self.candidate_failure(false, cx)),
            )
            .child(filter_actions)
            .children(filter_open.then(|| {
                column().child(filter).child(self.button(
                    "unsub-filter-btn",
                    self.local("应用筛选", "Apply filter"),
                    false,
                    |this, _, cx| {
                        this.form.unsubscribe.filter = this.value("unsub-filter", cx);
                        this.form.unsubscribe.selection.clear();
                        this.form.unsubscribe.confirmation.clear();
                        cx.notify();
                    },
                    cx,
                ))
            }))
            .child(self.unsubscribe_confirmation(cx));
        body = self.candidate_rows(body, cx);
        body = body.child(actions);
        for (domain, opened) in &self.form.unsubscribe.receipts {
            let message = format!(
                "{domain} · {}",
                if *opened {
                    self.local("已请求系统打开", "Sent to system opener")
                } else {
                    self.local("打开失败", "Could not open")
                }
            );
            body = body.child(if *opened {
                feedback::toast(message, [], theme)
            } else {
                feedback::inline(feedback::Tone::Error, message, theme)
            });
        }
        body
    }

    fn candidate_rows(&self, mut body: Div, cx: &Context<Self>) -> Div {
        let selection: Vec<_> = self
            .candidates()
            .filter(|(_, link)| self.form.unsubscribe.selection.contains(&link.key))
            .map(|(item, link)| {
                ToolTarget::new(
                    ToolObject::UnsubscribeCandidate,
                    link.key,
                    Some(item.account_id.clone()),
                )
            })
            .collect();
        for (i, (item, link)) in self.candidates().enumerate() {
            let selected = self.form.unsubscribe.selection.contains(&link.key);
            let key = link.key.clone();
            let scope = ToolRowScope {
                trigger: ToolTarget::new(
                    ToolObject::UnsubscribeCandidate,
                    key.clone(),
                    Some(item.account_id.clone()),
                ),
                selected: selection.clone(),
            };
            body = body.child(
                row_target::anchor(column(), &scope).child(
                    row()
                        .child(
                            Self::on_control(
                                state_control::checkbox(
                                    ("unsub-select", i),
                                    format!(
                                        "{} · {}",
                                        self.snapshot.i18n.text("native.b3.selectCandidate"),
                                        item.subject
                                    ),
                                    selected,
                                    self.snapshot.theme,
                                ),
                                move |this, _, cx| {
                                    if !this.form.unsubscribe.selection.remove(&key) {
                                        this.form.unsubscribe.selection.insert(key.clone());
                                    }
                                    cx.notify();
                                },
                                cx,
                            )
                            .flex_shrink_0(),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .child(div().truncate().child(item.subject.clone()))
                                .child(
                                    self.hint(format!("{} → {}", item.from_address, link.domain))
                                        .truncate(),
                                )
                                .child(self.hint(item.account_email.clone()).truncate()),
                        )
                        .children((!self.service.observe_only()).then(|| {
                            let open = self.button(
                                ("unsub-open-one", i),
                                self.local("打开…", "Open…"),
                                false,
                                move |this, w, cx| {
                                    this.confirm_unsubscribe(vec![link.clone()], w, cx);
                                },
                                cx,
                            );
                            #[cfg(feature = "ui-harness")]
                            if i == 0 {
                                return crate::harness::control_target(
                                    "b3-unsub-first-action",
                                    open,
                                )
                                .into_any_element();
                            }
                            open.into_any_element()
                        })),
                ),
            );
        }
        body
    }
}

fn link_for(item: &UnsubscribeItemDto) -> Option<Link> {
    let url = url::Url::parse(&item.unsubscribe_url).ok()?;
    let domain = match url.scheme() {
        "https" | "http" if url.username().is_empty() && url.password().is_none() => {
            url.host_str()?
        }
        "mailto" => {
            let (local, domain) = url.path().rsplit_once('@')?;
            if local.contains([',', ';', '@', '%']) || !super::logic::valid_email(url.path()) {
                return None;
            }
            domain
        }
        _ => return None,
    };
    Some(Link {
        key: item.message_id.clone(),
        domain: domain.to_owned(),
        url: url.to_string(),
    })
}

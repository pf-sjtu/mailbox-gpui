//! 个人临时地址和邮件的原生视图。

mod detail;

use gpui_kit::{
    Context, Div, InteractiveElement, IntoElement, ParentElement, StatefulInteractiveElement,
    Styled, div,
};
use mailbox_service::dtos::TempMailAddressDto;

use super::{ADDRESS_PAGE, TempMode, WorkspacesView, personal_mode};
use crate::actions::catalog::ActionId as Id;
use crate::views::ui::{self, view_state};
use crate::views::workspaces::{
    row_target::{self, ToolObject, ToolRowScope, ToolTarget},
    widgets::{column, row},
};

impl WorkspacesView {
    pub(in crate::views::workspaces) fn render_temp(&self, wide: bool, cx: &Context<Self>) -> Div {
        let personal = personal_mode(self.temp.mode);
        let theme = self.snapshot.theme;
        column()
            .child(
                ui::segmented(theme)
                    .id("tempmail-mode")
                    .role(gpui_kit::Role::RadioGroup)
                    .aria_label(self.snapshot.i18n.text("native.b3.temporaryMailMode"))
                    .self_start()
                    .child(self.on_control(
                        ui::segment(
                            "temp-personal",
                            self.text("我的临时地址", "My temporary addresses"),
                            personal,
                            theme,
                        ),
                        self.idle(),
                        |this, w, cx| {
                            this.temp.mode = TempMode::Personal;
                            this.global.reset(cx);
                            this.notice = None;
                            this.refresh_temp(false, w, cx);
                        },
                        cx,
                    ))
                    .child(self.on_control(
                        ui::segment(
                            "temp-global",
                            self.text("全局管理收件箱", "Global admin inbox"),
                            !personal,
                            theme,
                        ),
                        self.idle(),
                        |this, _, cx| {
                            this.temp.mode = TempMode::Global;
                            this.notice = None;
                            cx.notify();
                        },
                        cx,
                    )),
            )
            .child(if self.temp.config.is_none() && !self.idle() {
                self.hint(self.snapshot.i18n.text("native.b3.loadingServiceSettings"))
            } else if self.temp.config.is_none() && self.list_error.is_some() {
                self.list_failure(
                    self.snapshot
                        .i18n
                        .text("native.b3.couldntLoadTemporaryMailSettings"),
                    self.snapshot
                        .i18n
                        .text("native.b3.serviceAvailabilityCouldntBeDetermined"),
                    cx,
                )
            } else if !self.temp.configured() || (!personal && !self.temp.admin_allowed()) {
                self.render_temp_unconfigured(personal, cx)
            } else if personal {
                self.render_personal(wide, cx)
            } else {
                self.render_global(cx)
            })
    }

    fn render_temp_unconfigured(&self, personal: bool, cx: &Context<Self>) -> Div {
        let detail = if !personal && self.temp.configured() {
            self.snapshot
                .i18n
                .text("native.b3.adminInboxIsManualAndReadOnlyAccess")
        } else if !personal {
            self.snapshot
                .i18n
                .text("native.b3.adminInboxIsManualAndReadOnlyConfigure")
        } else {
            self.snapshot
                .i18n
                .text("native.b3.configureTheWorkerDomainAndAdminTokenTo")
        };
        let setting = if !personal && self.temp.configured() {
            "settings.advanced.tempmail-admin"
        } else {
            "settings.advanced.tempmail-endpoint"
        };
        view_state::failure(
            self.snapshot
                .i18n
                .text("native.b3.temporaryMailServiceIsNotReady"),
            detail,
            [self
                .button(
                    "temp-open-settings",
                    self.snapshot
                        .i18n
                        .text("native.b3.openTemporaryMailSettings"),
                    true,
                    self.idle(),
                    move |this, w, cx| this.open_tool_setting(setting, w, cx),
                    cx,
                )
                .into_any_element()],
            self.snapshot.theme,
        )
    }

    #[expect(
        clippy::too_many_lines,
        reason = "视图按阅读顺序声明控件、状态和对应动作"
    )]
    fn render_personal(&self, wide: bool, cx: &Context<Self>) -> Div {
        if !wide && self.temp.selected.is_some() {
            return column()
                .child(
                    self.button(
                        "temp-back-addresses",
                        self.snapshot.i18n.text("native.b3.backToAddresses"),
                        false,
                        self.idle(),
                        |this, _, cx| {
                            this.temp.selected = None;
                            this.temp.selected_label = None;
                            this.temp.release_body(cx);
                            this.notice = None;
                            cx.notify();
                        },
                        cx,
                    )
                    .self_start(),
                )
                .child(self.render_temp_messages(cx));
        }
        let page = self.temp.offset / ADDRESS_PAGE + 1;
        let total = self.temp.total;
        let state = self.list_state(!self.temp.addresses.is_empty());
        let new_address = || {
            self.button(
                "temp-new",
                self.text("新建地址", "New address"),
                true,
                self.personal_write(),
                Self::create_temp,
                cx,
            )
        };
        let list = column()
            .child(
                row()
                    .children(
                        (state != view_state::ListState::Empty || !self.temp.query.is_empty())
                            .then(new_address),
                    )
                    .child(self.render_search(self.text("搜索地址", "Search addresses"), cx))
                    .children((total > 0).then(|| {
                        self.hint(format!(
                            "{} · {total}",
                            self.snapshot.i18n.text("tempmail.statAddresses")
                        ))
                    })),
            )
            .children(
                self.cached_read_failure(
                    state == view_state::ListState::Content,
                    self.snapshot
                        .i18n
                        .text("native.b3.couldntLoadTemporaryAddresses"),
                    cx,
                ),
            )
            .children(match state {
                view_state::ListState::Content => None,
                view_state::ListState::Loading => {
                    Some(self.hint(self.snapshot.i18n.text("native.b3.loadingAddresses")))
                }
                view_state::ListState::Failed => Some(
                    self.list_failure(
                        self.snapshot
                            .i18n
                            .text("native.b3.couldntLoadTemporaryAddresses"),
                        self.snapshot
                            .i18n
                            .text("native.b3.theTemporaryMailServiceDidNotReturnThe"),
                        cx,
                    ),
                ),
                view_state::ListState::Empty => {
                    let has_query = !self.temp.query.is_empty();
                    Some(view_state::empty(
                        self.snapshot
                            .i18n
                            .text("native.b3.noTemporaryAddressesHere"),
                        if has_query {
                            self.snapshot
                                .i18n
                                .text("native.b3.noAddressesMatchYourSearch")
                        } else {
                            self.snapshot
                                .i18n
                                .text("native.b3.createAnAddressToReceiveAndSendTemporary")
                        },
                        if has_query {
                            self.button(
                                "temp-clear-search",
                                self.snapshot.i18n.text("native.ui.clearSearch"),
                                false,
                                self.idle(),
                                |this, w, cx| {
                                    this.clear_search_value(w, cx);
                                    this.search_temp(String::new(), w, cx);
                                },
                                cx,
                            )
                            .into_any_element()
                        } else {
                            new_address().into_any_element()
                        },
                        self.snapshot.theme,
                    ))
                }
            })
            .children(
                self.temp
                    .addresses
                    .iter()
                    .map(|address| self.render_temp_address(address, cx)),
            )
            .children((page > 1 || i64::from(ADDRESS_PAGE) < total).then(|| {
                row()
                    .child(self.button(
                        "temp-prev",
                        self.text("上一页", "Previous"),
                        false,
                        self.idle() && page > 1,
                        |this, w, cx| {
                            this.temp.offset = this.temp.offset.saturating_sub(ADDRESS_PAGE);
                            this.load_personal(false, w, cx);
                        },
                        cx,
                    ))
                    .child(self.hint(format!("{page}")))
                    .child(self.button(
                        "temp-next",
                        self.text("下一页", "Next"),
                        false,
                        self.idle()
                            && i64::from(self.temp.offset.saturating_add(ADDRESS_PAGE)) < total,
                        |this, w, cx| {
                            this.temp.offset = this.temp.offset.saturating_add(ADDRESS_PAGE);
                            this.load_personal(false, w, cx);
                        },
                        cx,
                    ))
            }));
        let detail = (wide && self.temp.selected.is_some()).then(|| self.render_temp_messages(cx));
        Self::tool_list_detail(list, detail)
    }

    fn render_temp_address(&self, address: &TempMailAddressDto, cx: &Context<Self>) -> Div {
        let id = &address.id;
        let label = address.label.as_ref().map_or_else(
            || address.address.clone(),
            |label| format!("{label} · {}", address.address),
        );
        let selected_id = id.clone();
        let open = id.clone();
        let keep = id.clone();
        let delete = id.clone();
        let copy = address.address.clone();
        let delete_address = copy.clone();
        let send_pending = self
            .temp
            .send
            .as_ref()
            .is_some_and(|send| &send.address == id);
        let scope =
            ToolRowScope::single(ToolTarget::new(ToolObject::TempAddress, id.clone(), None));
        let items = vec![
            self.menu_item(Id::OpenTempAddress, self.idle(), cx, move |this, w, cx| {
                this.select_temp(open.clone(), w, cx);
            }),
            self.menu_item(Id::CopyAddress, self.idle(), cx, move |this, _, cx| {
                this.copy(copy.clone(), cx);
            }),
            self.menu_item(
                Id::KeepTempAddress,
                self.personal_write(),
                cx,
                move |this, w, cx| this.pin_temp(keep.clone(), w, cx),
            ),
            self.menu_item(
                Id::DeleteTempAddress,
                self.personal_write() && !send_pending,
                cx,
                move |this, w, cx| {
                    this.delete_temp(delete.clone(), &delete_address, w, cx);
                },
            ),
        ];
        div().child(
            self.menu_row(
                row_target::anchor(self.card(), &scope),
                &scope,
                label.clone(),
                items,
            )
            .child(
                self.button(
                    format!("temp-select-{}", id.clone()),
                    label,
                    false,
                    self.idle(),
                    move |this, w, cx| this.select_temp(selected_id.clone(), w, cx),
                    cx,
                )
                .self_start()
                .max_w_full()
                .overflow_hidden(),
            )
            .child(self.hint(format!(
                "{} {} · {} {}",
                self.snapshot.i18n.text("native.b3.received"),
                address.mail_count,
                self.snapshot.i18n.text("native.b3.sent"),
                address.send_count
            ))),
        )
    }

    fn address_actions(&self, id: &str, address: &str, cx: &Context<Self>) -> Div {
        let pin_id = id.to_owned();
        let delete_id = id.to_owned();
        let to_copy = address.to_owned();
        let to_delete = address.to_owned();
        let send_pending = self
            .temp
            .send
            .as_ref()
            .is_some_and(|send| send.address == id);
        row()
            .child(self.button(
                format!("temp-copy-{id}"),
                self.text("复制地址", "Copy address"),
                false,
                self.idle(),
                move |this, _, cx| this.copy(to_copy.clone(), cx),
                cx,
            ))
            .child(self.button(
                format!("temp-pin-{id}"),
                self.text("保留到邮箱", "Keep in mailbox"),
                false,
                self.personal_write(),
                move |this, w, cx| this.pin_temp(pin_id.clone(), w, cx),
                cx,
            ))
            .child(self.button(
                format!("temp-delete-{id}"),
                self.text("删除", "Delete"),
                false,
                self.personal_write() && !send_pending,
                move |this, w, cx| this.delete_temp(delete_id.clone(), &to_delete, w, cx),
                cx,
            ))
    }
}

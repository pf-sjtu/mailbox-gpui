//! 全局收件箱仅提供手动读取。个人和全局详情共用无远图正文。

use gpui_kit::{App, Context, Div, IntoElement, ParentElement, Styled, Window, div, px};
use mailbox_service::{
    dtos::TempMailMessageDetailDto,
    tempmail::{
        GlobalInboxDetailRequest, GlobalInboxItem, GlobalInboxPageRequest,
        temp_mail_global_inbox_detail, temp_mail_global_inbox_page,
    },
};

use super::{
    WorkspacesView,
    logic::{personal_mode, verification_code},
    row_target::{self, ToolObject, ToolRowScope, ToolTarget},
    widgets::{column, row},
};
use crate::html_view::{
    SafeDocument, parse_html, parse_plain_text,
    render::{ReaderOptions, ReaderState},
    safe_preview::open_safe_browser_preview,
};

#[derive(Default)]
pub(super) struct GlobalInbox {
    pub(super) offset: u32,
    next: Option<u32>,
    history: Vec<u32>,
    loaded: bool,
    rows: Vec<GlobalInboxItem>,
    body: Option<TempBody>,
}

pub(super) struct TempBody {
    pub(super) reader: ReaderState,
    pub(super) sender: String,
    pub(super) subject: String,
    document: SafeDocument,
    html: Option<String>,
    code: Option<String>,
}

impl TempBody {
    pub(super) fn new(
        sender: String,
        subject: String,
        body: String,
        is_html: bool,
        code: Option<String>,
    ) -> Self {
        let document = if is_html {
            parse_html(&body)
        } else {
            parse_plain_text(&body)
        };
        Self {
            reader: ReaderState::default(),
            sender,
            subject,
            document,
            html: is_html.then_some(body),
            code,
        }
    }

    pub(super) fn from_detail(detail: TempMailMessageDetailDto) -> Self {
        let code = detail
            .codes
            .into_iter()
            .next()
            .or_else(|| verification_code(&detail.subject).map(str::to_owned))
            .or_else(|| {
                detail
                    .text
                    .as_deref()
                    .and_then(verification_code)
                    .map(str::to_owned)
            });
        let is_html = detail.html.is_some();
        Self::new(
            detail.source,
            detail.subject,
            detail.html.or(detail.text).unwrap_or_default(),
            is_html,
            code,
        )
    }
}

impl GlobalInbox {
    pub(super) fn release_body(&mut self, cx: &mut App) {
        if let Some(body) = self.body.take() {
            body.reader.release_images(cx);
        }
    }

    pub(super) fn reset(&mut self, cx: &mut App) {
        self.release_body(cx);
        *self = Self::default();
    }
}

impl WorkspacesView {
    pub(super) fn load_global(&mut self, offset: u32, window: &mut Window, cx: &mut Context<Self>) {
        if personal_mode(self.temp.mode) || !self.idle() || !self.temp.admin_allowed() {
            return;
        }
        self.read(
            async move {
                temp_mail_global_inbox_page(GlobalInboxPageRequest { offset })
                    .await
                    .map_err(|error| format!("{} · {}", error.code, error.message))
            },
            move |this, page, _, cx| {
                if this.route != super::WorkspaceRoute::TempMail || personal_mode(this.temp.mode) {
                    return;
                }
                let global = &mut this.global;
                if offset > global.offset {
                    global.history.push(global.offset);
                } else if offset < global.offset {
                    global.history.pop();
                }
                global.release_body(cx);
                global.offset = offset;
                global.rows = page.items;
                global.next = page.next_offset;
                global.loaded = true;
            },
            window,
            cx,
        );
    }

    fn global_detail(&mut self, id: i64, window: &mut Window, cx: &mut Context<Self>) {
        if personal_mode(self.temp.mode) || !self.idle() || !self.temp.admin_allowed() {
            return;
        }
        let offset = self.global.offset;
        self.run(
            async move {
                temp_mail_global_inbox_detail(GlobalInboxDetailRequest { id, offset })
                    .await
                    .map_err(|error| format!("{} · {}", error.code, error.message))
            },
            |this, detail, _, cx| {
                if this.route != super::WorkspaceRoute::TempMail || personal_mode(this.temp.mode) {
                    return;
                }
                this.global.release_body(cx);
                this.global.body = Some(TempBody::from_detail(detail));
            },
            window,
            cx,
        );
    }

    pub(super) fn render_global(&self, cx: &Context<Self>) -> Div {
        use crate::views::ui::view_state;
        let previous = self.global.history.last().copied();
        let next = self.global.next;
        let state = self.list_state(!self.global.rows.is_empty());
        column()
            .child(self.card().child(self.heading(self.snapshot.i18n.text("native.b3.adminInboxManualReadOnly")))
                .child(self.hint(self.text("这里可能包含其他地址的邮件。仅手动读取，不自动同步、提醒、存档或发信。",
                    "May contain mail for other addresses. Read manually, with no automatic sync, notifications, archiving or sending."))))
            .children(self.cached_read_failure(state == view_state::ListState::Content,
                self.snapshot.i18n.text("native.b3.couldntLoadTheAdminInbox"), cx))
            .children(match state {
                view_state::ListState::Content => None,
                view_state::ListState::Loading => Some(self.hint(self.snapshot.i18n.text("native.b3.loadingTheAdminInbox"))),
                view_state::ListState::Failed => Some(self.list_failure(
                    self.snapshot.i18n.text("native.b3.couldntLoadTheAdminInbox"),
                    self.snapshot.i18n.text("native.b3.noDataIsAvailableForTheCurrentPage"), cx)),
                view_state::ListState::Empty => Some(view_state::empty(
                    self.snapshot.i18n.text("native.b3.noAdministratorMailHere"),
                    if self.global.loaded { self.snapshot.i18n.text("native.b3.theServiceReturnedNoMessagesForThisPage") }
                    else { self.snapshot.i18n.text("native.b3.theAdminInboxLoadsOnlyOnRequest") },
                    self.button("temp-global-read", self.snapshot.i18n.text("native.b3.loadInbox"), false,
                        self.idle(), |this, w, cx| this.load_global(this.global.offset, w, cx), cx).into_any_element(),
                    self.snapshot.theme,
                )),
            })
            .children(self.global.rows.iter().map(|item| {
                let id = item.id;
                let scope = ToolRowScope::single(ToolTarget::new(ToolObject::TempAdminMail, id.to_string(), None));
                let menu = vec![self.menu_item(crate::actions::catalog::ActionId::OpenTempMail, self.idle(), cx,
                    move |this, w, cx| this.global_detail(id, w, cx))];
                self.menu_row(row_target::anchor(row(), &scope), &scope, item.subject.clone(), menu)
                    .child(self.button(format!("temp-global-mail-{id}"), &item.subject, false, self.idle(),
                    move |this, w, cx| this.global_detail(id, w, cx), cx))
                    .child(self.hint(format!("{} → {} · {}", item.source, item.address, item.created_at)))
            }))
            .children((previous.is_some() || next.is_some()).then(|| row()
                .child(self.button("temp-global-prev", self.text("上一页", "Previous"), false, previous.is_some() && self.idle(),
                    move |this, w, cx| if let Some(offset) = previous { this.load_global(offset, w, cx); }, cx))
                .child(self.button("temp-global-next", self.text("下一页", "Next"), false, next.is_some() && self.idle(),
                    move |this, w, cx| if let Some(offset) = next { this.load_global(offset, w, cx); }, cx))))
            .children(self.global.body.as_ref().map(|body| self.render_temp_body(body, true, cx)))
    }

    pub(super) fn render_temp_body(
        &self,
        body: &TempBody,
        global: bool,
        cx: &Context<Self>,
    ) -> Div {
        let i18n = self.snapshot.i18n;
        let options = ReaderOptions {
            i18n,
            original_light_bg: false,
            search_term: "",
            on_link: None,
            on_link_context: None,
            bitmaps: None,
            remote_images: None,
            remote_notice_in_header: false,
            selection_focus: None,
        };
        let mut tools = row();
        if !global {
            if let Some(code) = body.code.clone() {
                tools = tools.child(self.button(
                    "temp-active-otp",
                    format!("{} {code}", self.text("复制验证码", "Copy code")),
                    false,
                    self.idle(),
                    move |this, _, cx| this.copy(code.clone(), cx),
                    cx,
                ));
            }
            if body.html.is_some() {
                tools = tools.child(self.button(
                    "temp-preview",
                    self.text("在浏览器查看安全版", "Open safe browser preview"),
                    false,
                    self.idle(),
                    |this, _, cx| {
                        if !personal_mode(this.temp.mode) {
                            return;
                        }
                        if let Some(body) = &this.temp.body
                            && let Some(html) = &body.html
                            && let Err(error) = open_safe_browser_preview(html, &body.subject, cx)
                        {
                            this.tell(error, true, cx);
                        }
                    },
                    cx,
                ));
            }
        }
        self.card()
            .child(self.heading(body.subject.clone()))
            .child(self.hint(body.sender.clone()))
            .child(tools)
            .children(
                (body.document.blocked_remote_images() > 0)
                    .then(|| self.hint(self.text("远程图片已拦截", "Remote images blocked"))),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .h(px(460.))
                    .child(
                        body.reader
                            .render(&body.document, self.snapshot.theme, &options),
                    ),
            )
    }
}

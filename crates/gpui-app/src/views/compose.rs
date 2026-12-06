//! 原生撰写数据和输入状态。
use super::{WorkspaceRoute, reader::MailSelection, shell::Shell};
use crate::state::MailQuery;
use gpui_kit::{
    App, AppContext, Context, Entity, Focusable, Subscription, Window,
    component::input::{InputEvent, InputState, TextareaState},
};
use mailbox_service::{
    dtos::{
        ComposeAddressDto, ComposeAttachmentDto, ComposeEditDto, ComposeSendRequestDto,
        IdentityDto, SignatureDto, TemplateDto,
    },
    message::compose_attachment::picker::PickedAttachment,
};
use uuid::Uuid;

#[derive(Clone, Copy, Default, Eq, PartialEq)]
pub(super) enum ComposeMode {
    #[default]
    Closed,
    Inline,
    Focus,
    Minimized,
}

pub(super) enum Next {
    Route(WorkspaceRoute),
    Setting(&'static str, Option<String>, Option<String>),
    Query(MailQuery),
    Read(Box<MailSelection>),
    Notification(MailQuery, Box<MailSelection>),
    Close,
}

#[allow(
    clippy::struct_excessive_bools,
    reason = "抄送表单、草稿保存和发送交互各有独立状态"
)]
pub(super) struct Composer {
    pub mode: ComposeMode,
    pub account: Option<String>,
    pub identity: Option<String>,
    pub signature: Option<String>,
    pub identities: Vec<IdentityDto>,
    pub signatures: Vec<SignatureDto>,
    pub templates: Vec<TemplateDto>,
    pub attachments: Vec<PickedAttachment>,
    pub session: Uuid,
    pub origin: Option<String>,
    pub draft: Option<String>,
    pub intent: Uuid,
    pub to: Entity<InputState>,
    pub(super) show_copy_fields: bool,
    pub(super) fields_scroll: gpui_kit::ScrollHandle,
    pub(super) fields_focus: gpui_kit::FocusHandle,
    pub(super) show_sender_fields: bool,
    pub cc: Entity<InputState>,
    pub bcc: Entity<InputState>,
    pub subject: Entity<InputState>,
    pub body: Entity<TextareaState>,
    pub quoted: String,
    pub include_quote: bool,
    pub dirty: bool,
    pub revision: u64,
    pub saving: bool,
    pub sending: bool,
    pub next: Option<Next>,
    pub pick: Option<Uuid>,
    pub pick_status: Option<String>,
    pub notice: Option<String>,
    pub suggestions: Vec<String>,
    pub suggestion_field: Option<Entity<InputState>>,
    pub ai_job: Option<String>,
    pub ai_preview: Option<String>,
}

impl Composer {
    pub(super) fn new(window: &mut Window, cx: &mut Context<Shell>) -> Self {
        let mut field = || cx.new(|cx| InputState::new(window, cx));
        Self {
            to: field(),
            show_copy_fields: false,
            show_sender_fields: false,
            cc: field(),
            bcc: field(),
            subject: field(),
            body: cx.new(|cx| TextareaState::new(window, cx)),
            fields_scroll: gpui_kit::ScrollHandle::new(),
            fields_focus: cx.focus_handle(),
            mode: ComposeMode::Closed,
            account: None,
            identity: None,
            signature: None,
            identities: Vec::new(),
            signatures: Vec::new(),
            templates: Vec::new(),
            attachments: Vec::new(),
            session: Uuid::new_v4(),
            origin: None,
            draft: None,
            intent: Uuid::new_v4(),
            quoted: String::new(),
            include_quote: true,
            dirty: false,
            revision: 0,
            saving: false,
            sending: false,
            next: None,
            pick: None,
            pick_status: None,
            notice: None,
            suggestions: Vec::new(),
            suggestion_field: None,
            ai_job: None,
            ai_preview: None,
        }
    }

    pub(super) fn subscribe(&self, window: &Window, cx: &mut Context<Shell>) -> Vec<Subscription> {
        let mut subscriptions: Vec<_> = [&self.to, &self.cc, &self.bcc, &self.subject]
            .into_iter()
            .map(|input| {
                cx.subscribe_in(
                    input,
                    window,
                    |this, source, event: &InputEvent, window, cx| {
                        if matches!(event, InputEvent::Change) && this.composer.is_open() {
                            this.compose_changed(window, cx);
                            if [
                                this.composer.to.entity_id(),
                                this.composer.cc.entity_id(),
                                this.composer.bcc.entity_id(),
                            ]
                            .contains(&source.entity_id())
                            {
                                this.autocomplete(source.clone(), window, cx);
                            }
                        }
                    },
                )
            })
            .collect();
        subscriptions.push(cx.subscribe_in(
            &self.body,
            window,
            |this, _, event: &InputEvent, window, cx| {
                if matches!(event, InputEvent::Change) && this.composer.is_open() {
                    this.compose_changed(window, cx);
                }
            },
        ));
        subscriptions
    }

    pub(super) fn is_open(&self) -> bool {
        self.mode != ComposeMode::Closed
    }
    pub(super) fn is_focused(&self) -> bool {
        self.mode == ComposeMode::Focus
    }
    pub(super) fn is_visible(&self) -> bool {
        matches!(self.mode, ComposeMode::Inline | ComposeMode::Focus)
    }
    pub(super) fn protected(&self, _: &App) -> bool {
        self.dirty || self.saving || self.sending || self.pick.is_some()
    }

    pub(super) fn typing(&self, window: &Window, cx: &App) -> bool {
        self.is_visible()
            && ([&self.to, &self.cc, &self.bcc, &self.subject]
                .into_iter()
                .any(|input| input.focus_handle(cx).is_focused(window))
                || self.body.focus_handle(cx).is_focused(window))
    }

    pub(super) fn guard_route(&mut self, route: WorkspaceRoute, cx: &App) -> bool {
        if self.is_visible() && route != WorkspaceRoute::Mail && self.protected(cx) {
            self.next = Some(Next::Route(route));
            true
        } else {
            if self.is_visible() && route != WorkspaceRoute::Mail {
                self.mode = ComposeMode::Minimized;
            }
            false
        }
    }

    pub(super) fn clear(&mut self, window: &mut Window, cx: &mut Context<Shell>) {
        self.mode = ComposeMode::Closed;
        self.show_copy_fields = false;
        self.show_sender_fields = false;
        for field in [&self.to, &self.cc, &self.bcc, &self.subject] {
            field.update(cx, |input, cx| input.set_value("", window, cx));
        }
        self.body
            .update(cx, |input, cx| input.set_value("", window, cx));
        self.account = None;
        self.identity = None;
        self.signature = None;
        self.identities.clear();
        self.signatures.clear();
        self.templates.clear();
        self.attachments.clear();
        self.quoted.clear();
        self.origin = None;
        self.draft = None;
        self.session = Uuid::new_v4();
        self.intent = Uuid::new_v4();
        self.saving = false;
        self.sending = false;
        self.dirty = false;
        self.revision = 0;
        self.include_quote = true;
        self.next = None;
        self.pick_status = None;
        self.pick = None;
        self.notice = None;
        self.suggestions.clear();
        self.suggestion_field = None;
        self.ai_job = None;
        self.ai_preview = None;
    }

    pub(super) fn has_recipient(&self, cx: &App) -> bool {
        !addresses(&self.to.read(cx).value()).is_empty()
    }

    pub(super) fn request(&self, cx: &App) -> Option<ComposeSendRequestDto> {
        let mut body = self.body.read(cx).value().to_string();
        if let Some(signature) = self.signature.as_ref().and_then(|id| {
            self.signatures
                .iter()
                .find(|entry| &entry.signature_id == id)
        }) && !signature.text_body.trim().is_empty()
            && !body.ends_with(&signature.text_body)
        {
            body.push_str("\n\n");
            body.push_str(&signature.text_body);
        }
        if self.include_quote {
            body.push_str(&self.quoted);
        }
        Some(ComposeSendRequestDto {
            send_intent_id: Some(self.intent.to_string()),
            confirm_previous_not_sent: false,
            check_intent_only: false,
            account_id: self.account.clone()?,
            identity_id: self.identity.clone(),
            apply_signature: Some(false),
            to: addresses(&self.to.read(cx).value()),
            cc: addresses(&self.cc.read(cx).value()),
            bcc: addresses(&self.bcc.read(cx).value()),
            subject: self.subject.read(cx).value().to_string(),
            text_body: body,
            html_body: None,
            attachments: self
                .attachments
                .iter()
                .map(|a| ComposeAttachmentDto {
                    filename: a.filename.clone(),
                    mime_type: a.mime_type.clone(),
                    content_base64: None,
                    staged_id: Some(a.staged_id),
                })
                .collect(),
            request_read_receipt: false,
            draft_message_id: self.draft.clone(),
            compose_edit: Some(ComposeEditDto {
                version: 1,
                include_quoted_text: self.include_quote,
                quoted_suffix: self.quoted.clone(),
                identity_id: self.identity.as_ref().and_then(|id| id.parse().ok()),
            }),
        })
    }
}

pub(super) fn addresses(list: &str) -> Vec<ComposeAddressDto> {
    list.split([',', ';', '\n'])
        .map(str::trim)
        .filter(|address| !address.is_empty())
        .map(|address| ComposeAddressDto {
            display_name: None,
            address: address.to_owned(),
        })
        .collect()
}

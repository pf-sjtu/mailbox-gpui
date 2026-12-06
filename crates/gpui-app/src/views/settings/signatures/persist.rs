use super::{SettingsView, TaskKind};
use gpui_kit::{Context, Window};
use mailbox_service::{
    account::{identity_upsert, signature_upsert},
    dtos::{IdentityUpsertRequestDto, SignatureUpsertRequestDto},
};
impl SettingsView {
    pub(in crate::views::settings) fn save_signature(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(account_id) = self.form.signatures.account.clone() else {
            return;
        };
        let name = self.value("signature-name", cx).trim().to_owned();
        if name.is_empty() {
            return self.fail(
                "signature-save",
                self.local("请输入签名名称", "Enter a signature name"),
                cx,
            );
        }
        let form = &self.form.signatures;
        let entry = form.editing.and_then(|index| form.catalog.get(index));
        let request = SignatureUpsertRequestDto {
            account_id,
            name,
            text_body: self.signature_body.read(cx).value().to_string(),
            signature_id: entry.map(|value| value.signature_id.clone()),
            html_body: entry.and_then(|value| value.html_body.clone()),
        };
        self.blocking(
            "signature-save",
            TaskKind::Save,
            move || signature_upsert(request),
            window,
            cx,
            |this, saved, _, _| {
                let form = &mut this.form.signatures;
                if let Some(index) = form
                    .catalog
                    .iter()
                    .position(|entry| entry.signature_id == saved.signature_id)
                {
                    form.catalog[index] = saved;
                    form.editing = Some(index);
                } else {
                    form.editing = Some(form.catalog.len());
                    form.catalog.push(saved);
                }
            },
        );
    }

    pub(super) fn set_identity_signature(
        &mut self,
        signature: Option<String>,
        make_default: bool,
        window: &Window,
        cx: &Context<Self>,
    ) {
        let form = &self.form.signatures;
        let Some(index) = form.identity else {
            return;
        };
        let Some(identity) = form.identities.get(index) else {
            return;
        };
        let request = IdentityUpsertRequestDto {
            account_id: identity.account_id.clone(),
            identity_id: Some(identity.identity_id.clone()),
            display_name: identity.display_name.clone(),
            reply_to_display_name: identity.reply_to_display_name.clone(),
            reply_to_address: identity.reply_to_address.clone(),
            signature_id: if make_default {
                identity.signature_id.clone()
            } else {
                signature
            },
            is_default: make_default || identity.is_default,
        };
        self.blocking(
            "signature-identity-save",
            TaskKind::Save,
            move || identity_upsert(request),
            window,
            cx,
            move |this, saved, _, _| {
                let identities = &mut this.form.signatures.identities;
                if identities
                    .get(index)
                    .is_none_or(|entry| entry.identity_id != saved.identity_id)
                {
                    return;
                }
                if saved.is_default {
                    for identity in &mut *identities {
                        identity.is_default = false;
                    }
                }
                identities[index] = saved;
            },
        );
    }
}

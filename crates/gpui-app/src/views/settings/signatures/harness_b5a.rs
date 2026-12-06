use super::SettingsView;
use crate::views::settings::widgets::Job;
use gpui_kit::{Context, Window};

const NAME: &str = "B5a fixture signature";
const EDITED: &str = "B5a updated signature";

impl SettingsView {
    pub(in crate::views::settings) fn harness_signature_persist(
        &mut self,
        stage: u8,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> (u8, bool) {
        let form = &self.form.signatures;
        let editing = form.editing.and_then(|index| form.catalog.get(index));
        let identity = form.identity.and_then(|index| form.identities.get(index));
        let saved = |key| matches!(self.jobs.get(key), Some(Job::Done(_)));
        match stage {
            0 if saved("signatures-load") && identity.is_some() => {
                self.set_field("signature-name", NAME.to_owned(), window, cx);
                self.save_signature(window, cx);
            }
            1 if saved("signature-save") => {
                let entry = editing.expect("已加载本机合成签名");
                assert_eq!(entry.name, NAME);
                self.set_identity_signature(Some(entry.signature_id.clone()), false, window, cx);
            }
            2 if saved("signature-identity-save") => {
                let entry = editing.expect("已选择待更新签名");
                assert_eq!(
                    identity.and_then(|item| item.signature_id.as_ref()),
                    Some(&entry.signature_id)
                );
                self.set_field("signature-name", EDITED.to_owned(), window, cx);
                self.save_signature(window, cx);
            }
            3 if saved("signature-save") => {
                let entry = editing.expect("已加载更新后的签名");
                assert_eq!(entry.name, EDITED);
                assert_eq!(
                    identity.and_then(|item| item.signature_id.as_ref()),
                    Some(&entry.signature_id)
                );
                self.set_identity_signature(None, true, window, cx);
            }
            4 if saved("signature-identity-save") => {
                let entry = editing.expect("默认身份变更后保留签名");
                assert!(identity.is_some_and(|item| {
                    item.is_default && item.signature_id.as_ref() == Some(&entry.signature_id)
                }));
                println!("UI_B2_CHECK signature_create_update_and_assign=true");
                return (stage, true);
            }
            _ => return (stage, false),
        }
        (stage + 1, false)
    }
}

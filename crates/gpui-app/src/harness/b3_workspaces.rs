//! 生产工具页的确定性夹具状态。此模块仅由 ui-harness 编译。

use super::{WorkspacesView, ai_center::ModelGate};
use gpui_kit::{Context, Window};
use mailbox_service::dtos::{TempMailAddressDto, TempMailConfigStatusDto};

impl WorkspacesView {
    pub(in crate::views) fn harness_contact_tab_start(
        &self,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.focus.focus(w, cx);
    }

    pub(in crate::views) fn harness_contact_target(&self, group: bool, w: &Window) -> (bool, bool) {
        let index = if group { 1 } else { 3 };
        let active = if group {
            self.contacts.tab == super::contacts::ContactTab::Groups
        } else {
            self.contacts.show_vcards
        };
        (self.contact_focus[index].is_focused(w), active)
    }

    pub(in crate::views) fn harness_b3_workspaces(
        &mut self,
        name: &str,
        preview_message: uuid::Uuid,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.idle() {
            return false;
        }
        match name {
            "b3-contacts-detail" => {
                self.contacts.detail = self.contacts.rows.first().map(|row| row.contact_id.clone());
                if self.contacts.detail.is_none() {
                    return false;
                }
            }
            "b3-rules-preview" => {
                if self.rule.preview.is_none() {
                    self.snapshot.selected_message_id = Some(preview_message.to_string());
                    self.run_rule_preview(w, cx);
                    return false;
                }
            }
            "b3-tempmail-detail" => return self.harness_b4_temp_menu(true, cx),
            "b3-tempmail-read-error" => return self.harness_b3_temp_read_error(cx),
            "b3-ai-main" if !self.ai.show_cleanup => {
                self.ai.show_cleanup = true;
                self.load_cleanup(w, cx);
                return false;
            }
            "b3-ai-main" => return self.contract_cleanup_counts(1, 0),
            "b3-ai-empty" => self.ai.gate = Some(ModelGate::Ready),
            "b3-ai-error" => self.ai.gate = Some(ModelGate::Consent),
            "b3-tempmail-main" | "b3-tempmail-empty" => {
                self.temp.config = Some(TempMailConfigStatusDto {
                    worker_domain: Some("inbox.example.test".to_owned()),
                    email_domain: Some("sandbox.example.test".to_owned()),
                    has_admin_password: true,
                    global_inbox_enabled: false,
                    auto_grant_send: true,
                    auto_grant_balance: 20,
                });
                if name.ends_with("-main") {
                    self.temp.addresses = vec![
                        temp_address(12, "供应商注册", "long-vendor-onboarding-2026", 6),
                        temp_address(15, "Newsletter preview", "newsletter-review", 2),
                        temp_address(19, "区域活动 / Events", "regional-events", 0),
                    ];
                    self.temp.total = 3;
                }
            }
            "b3-contacts-empty" | "b3-contacts-error" => self.contacts.rows.clear(),
            "b3-rules-empty" | "b3-rules-error" => self.rule.rows.clear(),
            _ => {}
        }
        if matches!(
            name,
            "b3-contacts-error" | "b3-tasks-error" | "b3-rules-error"
        ) {
            self.report_list_error(
                "本机资料暂时无法读取 / Local records are temporarily unavailable",
                cx,
            );
        }
        cx.notify();
        true
    }
}

fn temp_address(id: i64, label: &str, local: &str, received: i64) -> TempMailAddressDto {
    TempMailAddressDto {
        id: format!("fixture-address-{id}"),
        address: format!("{local}@sandbox.example.test"),
        domain: "sandbox.example.test".into(),
        remote_id: Some(id),
        label: Some(label.into()),
        created_epoch_secs: 1_797_038_400,
        include_in_unified: false,
        status: "active".into(),
        unread_count: received.min(2),
        last_polled_at: None,
        mail_count: received,
        send_count: i64::from(received > 0),
        latest_mail: None,
    }
}

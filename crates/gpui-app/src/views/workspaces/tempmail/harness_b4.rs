//! B4 菜单专用的内存临时邮箱夹具。
use super::{
    TempMailAddressDto, TempMailConfigStatusDto, TempMailMessageDto, TempMode, WorkspacesView,
};
use gpui_kit::Context;

impl WorkspacesView {
    pub(in crate::views) fn harness_b3_temp_read_error(&mut self, cx: &mut Context<Self>) -> bool {
        if !self.harness_b4_temp_menu(true, cx) {
            return false;
        }
        self.temp.inbox_error = Some("隔离夹具模拟收件列表读取失败".to_owned());
        true
    }

    pub(in crate::views) fn harness_b4_temp_menu(
        &mut self,
        mail: bool,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.idle() {
            return false;
        }
        let id = "8dbf042a-3d63-450d-b9e2-244a1a9cc4df".to_owned();
        let address = "fixture@temporary.example.test".to_owned();
        let message = TempMailMessageDto {
            id: 431,
            source: "notice@example.test".into(),
            subject: "临时账户验证邮件".into(),
            created_at: "2026-12-05 14:00 +08:00".into(),
            codes: vec!["431092".into()],
            extracts: Vec::new(),
        };
        self.temp.mode = TempMode::default();
        self.temp.config = Some(TempMailConfigStatusDto {
            global_inbox_enabled: false,
            worker_domain: Some("temporary.example.test".into()),
            email_domain: Some("temporary.example.test".into()),
            has_admin_password: true,
            auto_grant_send: false,
            auto_grant_balance: 0,
        });
        self.temp.addresses = vec![TempMailAddressDto {
            id: id.clone(),
            address: address.clone(),
            domain: "temporary.example.test".into(),
            remote_id: Some(431),
            label: Some("临时验证".into()),
            created_epoch_secs: 1_796_434_200,
            include_in_unified: false,
            status: "active".into(),
            unread_count: 1,
            last_polled_at: None,
            mail_count: 1,
            send_count: 0,
            latest_mail: Some(message.clone()),
        }];
        self.temp.total = 1;
        self.temp.selected = mail.then_some(id);
        self.temp.selected_label = mail.then_some(address);
        self.temp.inbox = vec![message];
        self.temp.sent_view = false;
        cx.notify();
        true
    }
}

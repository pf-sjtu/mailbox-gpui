//! 从本地服务按账户批量匹配可见页标签。

use super::shell::Shell;
use gpui_kit::{Context, Window};
use mailbox_service::message::labels::{
    LabelMatchRequest, message_label_catalog, message_label_match,
};
use std::collections::HashMap;
use uuid::Uuid;

impl Shell {
    pub(super) fn load_row_labels(
        &self,
        entries: Vec<(Uuid, Uuid)>,
        generation: u64,
        window: &Window,
        cx: &Context<Self>,
    ) {
        if entries.is_empty() {
            return;
        }
        self.join(
            self.service.blocking(move || {
                let mut groups: HashMap<Uuid, Vec<Uuid>> = HashMap::new();
                for (account, id) in entries {
                    groups.entry(account).or_default().push(id);
                }
                groups
                    .into_iter()
                    .map(|(account, ids)| {
                        let mut labels = HashMap::<String, Vec<String>>::new();
                        for label in message_label_catalog(account)?.into_iter().take(32) {
                            let request = LabelMatchRequest {
                                account_id: account,
                                label: label.clone(),
                                message_ids: ids.clone(),
                            };
                            for id in message_label_match(request)? {
                                labels.entry(id).or_default().push(label.clone());
                            }
                        }
                        Ok((ids, labels))
                    })
                    .collect::<Result<Vec<_>, String>>()
            }),
            window,
            cx,
            move |this, result, _, cx| {
                if !this.list_generation.accepts(generation) {
                    return;
                }
                if let Ok(groups) = result {
                    for (ids, labels) in groups {
                        for id in ids {
                            this.state.labels.remove(&id.to_string());
                        }
                        this.state.labels.extend(labels);
                    }
                    cx.notify();
                }
            },
        );
    }
}

//! 联系人分页、编辑、分组和 vCard。

mod edit;
mod render;

use gpui_kit::{Context, Window};
use mailbox_service::{
    contacts::{
        ContactImportUndoRequest, ContactPageRequest, contact_group_expand, contact_group_list,
        contact_import_undo, contact_list, contact_page, contact_vcard_export,
        contact_vcard_import,
    },
    dtos::{
        ContactDto, ContactGroupDto, ContactGroupExpandRequestDto, ContactGroupExpansionDto,
        ContactGroupListRequestDto, ContactListRequestDto, ContactVcardExportRequestDto,
        ContactVcardImportRequestDto,
    },
};
use uuid::Uuid;

use super::{
    WorkspacesView,
    widgets::{FieldSpec, optional},
};

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum ContactTab {
    #[default]
    All,
    Groups,
    Deleted,
}

#[derive(Default)]
pub(super) struct Contacts {
    account: Option<String>,
    query: String,
    offset: u32,
    pub(super) tab: ContactTab,
    pub(super) show_vcards: bool,
    pub(super) detail: Option<String>,
    pub(super) rows: Vec<ContactDto>,
    more: bool,
    groups: Vec<ContactGroupDto>,
    expanded: Option<ContactGroupExpansionDto>,
    import_undo: Vec<Uuid>,
    import_errors: Vec<String>,
}

impl Contacts {
    fn deleted(&self) -> bool {
        self.tab == ContactTab::Deleted
    }

    pub(super) fn search_query(&self) -> &str {
        &self.query
    }
}

const LIMIT: u32 = 30;

impl WorkspacesView {
    pub(super) fn select_contact_account(&mut self, account: String) -> bool {
        if self.contacts.account.as_ref() != Some(&account) {
            self.contacts = Contacts {
                account: Some(account),
                ..Contacts::default()
            };
            return true;
        }
        false
    }

    pub(super) fn load_contacts(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(account) = self.account(self.contacts.account.as_deref()) else {
            return;
        };
        let id = account.account_id.clone();
        self.select_contact_account(id.clone());
        let query = self.contacts.query.clone();
        let offset = self.contacts.offset;
        let deleted = self.contacts.deleted();
        self.read_blocking(
            move || {
                let contacts = if deleted {
                    let mut all = contact_list(ContactListRequestDto {
                        account_id: id.clone(),
                        include_deleted: Some(true),
                    })?;
                    let query = query.to_lowercase();
                    all.retain(|contact| {
                        contact.is_deleted
                            && (query.is_empty()
                                || contact.display_name.to_lowercase().contains(&query)
                                || contact
                                    .emails
                                    .iter()
                                    .any(|email| email.address.to_lowercase().contains(&query)))
                    });
                    all.into_iter()
                        .skip(offset as usize)
                        .take((LIMIT + 1) as usize)
                        .collect()
                } else {
                    let account_id = Uuid::parse_str(&id).map_err(|error| error.to_string())?;
                    contact_page(ContactPageRequest {
                        account_id,
                        group_id: None,
                        query,
                        offset,
                        limit: LIMIT + 1,
                    })?
                };
                let groups = contact_group_list(ContactGroupListRequestDto { account_id: id })?;
                Ok((contacts, groups))
            },
            |this, (mut contacts, groups), w, cx| {
                if contacts.is_empty() && this.contacts.offset > 0 {
                    this.contacts.offset = this.contacts.offset.saturating_sub(LIMIT);
                    this.load_contacts(w, cx);
                    return;
                }
                this.contacts.more = contacts.len() > LIMIT as usize;
                contacts.truncate(LIMIT as usize);
                this.contacts.rows = contacts;
                this.contacts.groups = groups;
            },
            window,
            cx,
        );
    }

    pub(super) fn search_contacts(
        &mut self,
        query: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.contacts.query = query;
        self.contacts.offset = 0;
        self.load_contacts(window, cx);
    }

    fn expand_group(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        if self
            .contacts
            .expanded
            .as_ref()
            .is_some_and(|group| group.group_id == id)
        {
            self.contacts.expanded = None;
            cx.notify();
            return;
        }
        self.blocking(
            move || {
                contact_group_expand(ContactGroupExpandRequestDto {
                    group_id: id,
                    confirmation_threshold: None,
                })
            },
            |this, expanded, _, _| this.contacts.expanded = Some(expanded),
            window,
            cx,
        );
    }

    fn import_vcard(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.contacts.account.clone() else {
            return;
        };
        self.form(
            self.text("导入 vCard", "Import vCard"),
            self.text("粘贴一个或多个 vCard 联系人。", "Paste one or more vCards."),
            self.text("导入", "Import"),
            vec![FieldSpec::area("vCard", "")],
            move |this, values, w, cx| {
                if !this.account_write(&id) {
                    return;
                }
                let Some(vcard) = optional(&values[0]) else {
                    return;
                };
                let request = ContactVcardImportRequestDto {
                    account_id: id.clone(),
                    vcard,
                };
                this.blocking(
                    move || contact_vcard_import(request),
                    |this, receipt, w, cx| {
                        let text = format!(
                            "{} {} · {} {} · {} {}",
                            this.text("已导入", "Imported"),
                            receipt.imported_count,
                            this.text("冲突", "Conflicts"),
                            receipt.skipped_conflict_count,
                            this.text("失败", "Failed"),
                            receipt.failed_count
                        );
                        this.contacts.import_undo = receipt
                            .imported_ids
                            .into_iter()
                            .filter_map(|id| Uuid::parse_str(&id).ok())
                            .collect();
                        this.contacts.import_errors = receipt.failures;
                        this.close_dialog(w, cx);
                        this.tell(text, receipt.failed_count > 0, cx);
                        this.load_contacts(w, cx);
                    },
                    w,
                    cx,
                );
            },
            window,
            cx,
        );
    }

    fn undo_vcard_import(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.contacts.account.as_deref() else {
            return;
        };
        if !self.account_write(id) || self.contacts.import_undo.is_empty() {
            return;
        }
        let Ok(account_id) = Uuid::parse_str(id) else {
            return;
        };
        let request = ContactImportUndoRequest {
            account_id,
            contact_ids: self.contacts.import_undo.clone(),
        };
        self.blocking(
            move || contact_import_undo(request),
            |this, count, w, cx| {
                this.contacts.import_undo.clear();
                this.contacts.import_errors.clear();
                this.tell(
                    format!("{} {count}", this.text("已撤销导入", "Import reverted")),
                    false,
                    cx,
                );
                this.load_contacts(w, cx);
            },
            window,
            cx,
        );
    }

    fn export_vcard(&mut self, ids: Vec<String>, window: &mut Window, cx: &mut Context<Self>) {
        if ids.is_empty() {
            return;
        }
        self.blocking(
            move || contact_vcard_export(ContactVcardExportRequestDto { contact_ids: ids }),
            |this, export, _, cx| this.copy(export.vcard, cx),
            window,
            cx,
        );
    }
}

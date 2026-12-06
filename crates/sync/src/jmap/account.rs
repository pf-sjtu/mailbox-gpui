use super::*;
use mailbox_core::SpecialUse;
use mailbox_storage::DbService;
use serde::{Deserialize, Serialize};
use std::hash::BuildHasher;
use uuid::Uuid;

/// Runs a bounded account-wide JMAP bootstrap or delta and returns inserted rows and orphan blobs.
///
/// # Errors
///
/// A protocol, cancellation, or storage failure stops the run at its last committed page.
pub async fn sync_jmap_account<S: BuildHasher>(
    database: &DbService,
    source: &dyn JmapSource,
    account: AccountId,
    folders: &std::collections::HashMap<String, Folder, S>,
    cancelled: fn() -> bool,
) -> Result<(usize, Vec<String>), String> {
    let mut session = Session {
        database,
        source,
        account,
        folders,
        cancelled,
        orphaned: Vec::new(),
        references: Vec::new(),
    };
    let inserted = session.run().await?;
    Ok((inserted, session.orphaned))
}
const PAGE_SIZE: u32 = 50;
const PAGES_PER_RUN: usize = 8;

#[derive(Deserialize, Serialize)]
enum Bootstrap {
    Query {
        baseline: String,
        generation: String,
        query_state: Option<String>,
        position: u32,
    },
    Sweep {
        baseline: String,
        generation: String,
    },
    Complete,
}

struct Session<'a, S> {
    references: Vec<(mailbox_core::MessageId, String)>,
    database: &'a DbService,
    source: &'a dyn JmapSource,
    cancelled: fn() -> bool,
    orphaned: Vec<String>,
    account: Uuid,
    folders: &'a std::collections::HashMap<String, Folder, S>,
}

impl<S: BuildHasher> Session<'_, S> {
    async fn start_bootstrap(&self) -> Result<Bootstrap, String> {
        let baseline = self
            .source
            .email_state()
            .await
            .map_err(|error| error.to_string())?;
        Ok(Bootstrap::Query {
            baseline,
            generation: Uuid::new_v4().to_string(),
            query_state: None,
            position: 0,
        })
    }

    #[allow(clippy::too_many_lines)]
    async fn run(&mut self) -> Result<usize, String> {
        let account = self.account;
        let (bootstrap, mut state) = self
            .database
            .read(move |store| {
                Ok((
                    store.jmap_bootstrap_state(account)?,
                    store
                        .jmap_account_state(account)?
                        .and_then(|state| state.email_state),
                ))
            })
            .await
            .map_err(|error| error.to_string())?;
        let mut bootstrap = match bootstrap {
            Some(json) => serde_json::from_str(&json).map_err(|error| error.to_string())?,
            None => self.start_bootstrap().await?,
        };
        let mut inserted = 0;
        for _ in 0..PAGES_PER_RUN {
            if (self.cancelled)() {
                return Err("RUNTIME_CANCELLED".to_owned());
            }
            match bootstrap {
                Bootstrap::Query {
                    baseline,
                    generation,
                    query_state,
                    position,
                } => {
                    let (next_query_state, ids) = self
                        .source
                        .query_account_email_page(position, PAGE_SIZE)
                        .await
                        .map_err(|error| error.to_string())?;
                    if query_state.is_some_and(|current| current != next_query_state) {
                        bootstrap = self.start_bootstrap().await?;
                        self.commit(&bootstrap, None, None, Vec::new(), Vec::new())
                            .await?;
                        continue;
                    }
                    if ids.is_empty() {
                        bootstrap = Bootstrap::Sweep {
                            baseline,
                            generation,
                        };
                        self.commit(&bootstrap, None, None, Vec::new(), Vec::new())
                            .await?;
                        continue;
                    }
                    let count = u32::try_from(ids.len()).map_err(|error| error.to_string())?;
                    let position = position
                        .checked_add(count)
                        .ok_or("JMAP_QUERY_POSITION_OVERFLOW")?;
                    let rows = self.email_rows(&ids).await?;
                    bootstrap = Bootstrap::Query {
                        baseline,
                        generation: generation.clone(),
                        query_state: Some(next_query_state),
                        position,
                    };
                    inserted += self
                        .commit(&bootstrap, None, Some(generation), rows, Vec::new())
                        .await?;
                }
                Bootstrap::Sweep {
                    ref baseline,
                    ref generation,
                } => {
                    let current_generation = generation.clone();
                    let obsolete_ids = self
                        .database
                        .read(move |store| {
                            store.jmap_stale_email_page(account, &current_generation)
                        })
                        .await
                        .map_err(|error| error.to_string())?;
                    if obsolete_ids.is_empty() {
                        state = Some(baseline.clone());
                        bootstrap = Bootstrap::Complete;
                        self.commit(&bootstrap, state.clone(), None, Vec::new(), Vec::new())
                            .await?;
                    } else {
                        self.commit(&bootstrap, None, None, Vec::new(), obsolete_ids)
                            .await?;
                    }
                }
                Bootstrap::Complete => {
                    let since = state.as_deref().ok_or("JMAP_EMAIL_STATE_MISSING")?;
                    let changes = self
                        .source
                        .email_changes(since)
                        .await
                        .map_err(|error| error.to_string())?;
                    if changes.cannot_calculate_changes {
                        bootstrap = self.start_bootstrap().await?;
                        self.commit(&bootstrap, None, None, Vec::new(), Vec::new())
                            .await?;
                        continue;
                    }
                    if changes.has_more_changes && changes.new_state == since {
                        return Err("JMAP_CHANGES_STATE_STALLED".to_owned());
                    }
                    let mut ids = changes.created;
                    ids.extend(changes.updated);
                    ids.sort_unstable();
                    ids.dedup();
                    let rows = self.email_rows(&ids).await?;
                    state = Some(changes.new_state);
                    inserted += self
                        .commit(&bootstrap, state.clone(), None, rows, changes.destroyed)
                        .await?;
                    if !changes.has_more_changes {
                        break;
                    }
                }
            }
        }
        Ok(inserted)
    }

    async fn email_rows(
        &mut self,
        ids: &[String],
    ) -> Result<Vec<(MessageEnvelope, JmapMessageMapping)>, String> {
        let mut rows = Vec::new();
        for ids in ids.chunks(25) {
            let emails = self
                .source
                .get_emails(ids)
                .await
                .map_err(|error| error.to_string())?;
            for email in &emails {
                let row = self.email_row(email).ok_or("JMAP_FOLDER_DISCOVERY_STALE")?;
                if let Some(refs) = email.references_header() {
                    self.references.push((row.0.id, refs));
                }
                rows.push(row);
            }
        }
        Ok(rows)
    }

    fn email_row(&self, email: &JmapEmail) -> Option<(MessageEnvelope, JmapMessageMapping)> {
        // 本地模型每封只有一个所属夹。优先 Inbox，其他标签用稳定顺序选择。
        let folder = email
            .mailbox_ids
            .iter()
            .filter_map(|id| self.folders.get(id))
            .min_by_key(|folder| (folder.special_use != Some(SpecialUse::Inbox), folder.id))?;
        let envelope = jmap_email_to_envelope(self.account, folder.id, email);
        let mapping = JmapMessageMapping {
            account_id: self.account,
            folder_id: folder.id,
            message_id: envelope.id,
            email_id: email.id.clone(),
        };
        Some((envelope, mapping))
    }

    async fn commit(
        &mut self,
        bootstrap: &Bootstrap,
        email_state: Option<String>,
        generation: Option<String>,
        rows: Vec<(MessageEnvelope, JmapMessageMapping)>,
        destroyed: Vec<String>,
    ) -> Result<usize, String> {
        if (self.cancelled)() {
            return Err("RUNTIME_CANCELLED".to_owned());
        }
        let state = JmapAccountState {
            account_id: self.account,
            mailbox_state: None,
            email_state,
            error_json: None,
        };
        let progress = serde_json::to_string(bootstrap).map_err(|error| error.to_string())?;
        let references = std::mem::take(&mut self.references);
        let (inserted, orphaned) = self
            .database
            .write(move |store| {
                store.commit_jmap_sync_page_with_references(
                    &state,
                    &rows,
                    &destroyed,
                    Some(&progress),
                    generation.as_deref(),
                    &references,
                )
            })
            .await
            .map_err(|error| error.to_string())?;
        self.orphaned.extend(orphaned);
        Ok(inserted)
    }
}

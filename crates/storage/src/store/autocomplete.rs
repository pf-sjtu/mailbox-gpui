use crate::*;

impl MailboxStore {
    /// 记录本地 Sent / 定时发送收件人历史，供自动补全合并展示。
    ///
    /// # Errors
    ///
    /// 当历史写入失败时返回 `AppError::Storage`。
    pub fn record_recipient_history(
        &self,
        account_id: mailbox_core::AccountId,
        recipients: &[mailbox_core::EmailAddress],
    ) -> AppResult<()> {
        for recipient in recipients {
            let Ok(normalized) = normalize_contact_email(&recipient.address) else {
                continue;
            };
            let display_name = recipient
                .display_name
                .as_deref()
                .map(str::trim)
                .filter(|name| !name.is_empty());
            self.conn
                .execute(
                    "
                    INSERT INTO recipient_history (
                        account_id, normalized_address, address, display_name, hit_count, last_seen_at
                    )
                    VALUES (?1, ?2, ?3, ?4, 1, CURRENT_TIMESTAMP)
                    ON CONFLICT(account_id, normalized_address) DO UPDATE SET
                        address = excluded.address,
                        display_name = COALESCE(excluded.display_name, recipient_history.display_name),
                        hit_count = recipient_history.hit_count + 1,
                        last_seen_at = CURRENT_TIMESTAMP
                    ",
                    (
                        account_id.to_string(),
                        normalized,
                        recipient.address.trim(),
                        display_name,
                    ),
                )
                .map_err(|error| storage_error(&error))?;
        }
        Ok(())
    }

    /// 返回撰写收件人自动补全候选。
    ///
    /// # Errors
    ///
    /// 当联系人或历史地址查询失败时返回错误。
    pub fn autocomplete_recipients(
        &self,
        account_id: mailbox_core::AccountId,
        query: &str,
        limit: u32,
    ) -> AppResult<Vec<ContactAutocompleteSuggestion>> {
        let query = query.trim().to_ascii_lowercase();
        if query.is_empty() || limit == 0 {
            return Ok(Vec::new());
        }
        let limit = limit.min(8) as usize;
        // 只读连接也可能先于写连接打开尚未迁移的资料库。
        let has_recipient_history = self.table_exists("recipient_history")?;
        let mut history = self.recipient_history_by_address(account_id, has_recipient_history)?;
        let mut candidates =
            self.contact_autocomplete_candidates(account_id, &query, &mut history)?;
        candidates.extend(self.history_autocomplete_candidates(
            account_id,
            &query,
            history,
            has_recipient_history,
        )?);
        candidates.sort_by(|left, right| {
            right
                .prefix_match
                .cmp(&left.prefix_match)
                .then_with(|| {
                    right
                        .score
                        .partial_cmp(&left.score)
                        .unwrap_or(std::cmp::Ordering::Equal)
                })
                .then_with(|| {
                    right
                        .suggestion
                        .last_seen_at
                        .cmp(&left.suggestion.last_seen_at)
                })
                .then_with(|| {
                    left.suggestion
                        .address
                        .to_ascii_lowercase()
                        .cmp(&right.suggestion.address.to_ascii_lowercase())
                })
        });
        Ok(candidates
            .into_iter()
            .take(limit)
            .map(|candidate| candidate.suggestion)
            .collect())
    }

    pub(crate) fn contact_autocomplete_candidates(
        &self,
        account_id: mailbox_core::AccountId,
        query: &str,
        history: &mut HashMap<String, (u32, Option<String>)>,
    ) -> AppResult<Vec<RecipientCandidate>> {
        let mut statement = self
            .conn
            .prepare(
                "
                SELECT contacts.id, contacts.display_name, contacts.source, contacts.vip,
                    contact_emails.address, contact_emails.normalized_address
                FROM contacts
                JOIN contact_emails ON contact_emails.contact_id = contacts.id
                WHERE contacts.account_id = ?1
                    AND contacts.is_deleted = 0
                ORDER BY contacts.vip DESC, contact_emails.is_primary DESC,
                    contacts.sort_key COLLATE NOCASE, contact_emails.address COLLATE NOCASE
                ",
            )
            .map_err(|error| storage_error(&error))?;
        let rows = statement
            .query_map([account_id.to_string()], contact_autocomplete_row)
            .map_err(|error| storage_error(&error))?;
        let mut candidates = Vec::new();
        for row in rows {
            let (contact_id, display_name, source, vip, address, normalized_address) =
                row.map_err(|error| storage_error(&error))?;
            let Some((prefix_match, score)) =
                score_recipient_candidate(query, Some(&display_name), &address, source, vip, true)
            else {
                continue;
            };
            let (history_count, last_seen_at) =
                history.remove(&normalized_address).unwrap_or((0, None));
            candidates.push(RecipientCandidate {
                prefix_match,
                score: score + f64::from(history_count) * 10.0,
                suggestion: ContactAutocompleteSuggestion {
                    contact_id: Some(contact_id),
                    display_name: Some(display_name),
                    address,
                    source: Some(source),
                    vip,
                    unsaved: false,
                    history_count,
                    last_seen_at,
                },
            });
        }
        Ok(candidates)
    }

    fn history_autocomplete_candidates(
        &self,
        account_id: mailbox_core::AccountId,
        query: &str,
        history: HashMap<String, (u32, Option<String>)>,
        has_recipient_history: bool,
    ) -> AppResult<Vec<RecipientCandidate>> {
        let mut candidates = Vec::new();
        for (normalized_address, (history_count, last_seen_at)) in history {
            let Some(history_address) = self.history_address_for_normalized(
                account_id,
                &normalized_address,
                has_recipient_history,
            )?
            else {
                continue;
            };
            let Some((prefix_match, score)) = score_recipient_candidate(
                query,
                history_address.display_name.as_deref(),
                &history_address.address,
                ContactSource::AutoFromMail,
                false,
                false,
            ) else {
                continue;
            };
            candidates.push(RecipientCandidate {
                prefix_match,
                score: score + f64::from(history_count) * 10.0,
                suggestion: ContactAutocompleteSuggestion {
                    contact_id: None,
                    display_name: history_address.display_name,
                    address: history_address.address,
                    source: None,
                    vip: false,
                    unsaved: true,
                    history_count,
                    last_seen_at,
                },
            });
        }
        Ok(candidates)
    }

    fn recipient_history_by_address(
        &self,
        account_id: mailbox_core::AccountId,
        has_recipient_history: bool,
    ) -> AppResult<HashMap<String, (u32, Option<String>)>> {
        let mut statement = self
            .conn
            .prepare(
                "
                SELECT from_address, COUNT(*) AS count, MAX(created_at) AS last_seen_at
                FROM messages
                WHERE account_id = ?1
                GROUP BY LOWER(from_address)
                ",
            )
            .map_err(|error| storage_error(&error))?;
        let rows = statement
            .query_map([account_id.to_string()], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, i64>(1)?,
                    row.get::<_, Option<String>>(2)?,
                ))
            })
            .map_err(|error| storage_error(&error))?;
        let mut history = HashMap::new();
        for row in rows {
            let (address, count, last_seen_at) = row.map_err(|error| storage_error(&error))?;
            merge_history_entry(&mut history, &address, count, last_seen_at.as_deref());
        }
        if !has_recipient_history {
            return Ok(history);
        }
        let mut hist_stmt = self
            .conn
            .prepare(
                "
                SELECT address, hit_count, last_seen_at
                FROM recipient_history
                WHERE account_id = ?1
                ",
            )
            .map_err(|error| storage_error(&error))?;
        let hist_rows = hist_stmt
            .query_map([account_id.to_string()], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, i64>(1)?,
                    row.get::<_, Option<String>>(2)?,
                ))
            })
            .map_err(|error| storage_error(&error))?;
        for row in hist_rows {
            let (address, count, last_seen_at) = row.map_err(|error| storage_error(&error))?;
            merge_history_entry(&mut history, &address, count, last_seen_at.as_deref());
        }
        Ok(history)
    }

    fn history_address_for_normalized(
        &self,
        account_id: mailbox_core::AccountId,
        normalized_address: &str,
        has_recipient_history: bool,
    ) -> AppResult<Option<mailbox_core::EmailAddress>> {
        if has_recipient_history {
            let history = self
                .conn
                .query_row(
                    "
                SELECT display_name, address
                FROM recipient_history
                WHERE account_id = ?1 AND normalized_address = ?2
                LIMIT 1
                ",
                    (account_id.to_string(), normalized_address),
                    |row| {
                        Ok(mailbox_core::EmailAddress {
                            display_name: row.get::<_, Option<String>>(0)?,
                            address: row.get::<_, String>(1)?,
                        })
                    },
                )
                .optional()
                .map_err(|error| storage_error(&error))?;
            if history.is_some() {
                return Ok(history);
            }
        }
        let mut statement = self
            .conn
            .prepare(
                "
                SELECT from_display_name, from_address
                FROM messages
                WHERE account_id = ?1
                ORDER BY created_at DESC
                ",
            )
            .map_err(|error| storage_error(&error))?;
        let rows = statement
            .query_map([account_id.to_string()], |row| {
                Ok(mailbox_core::EmailAddress {
                    display_name: row.get::<_, Option<String>>(0)?,
                    address: row.get::<_, String>(1)?,
                })
            })
            .map_err(|error| storage_error(&error))?;
        for row in rows {
            let address = row.map_err(|error| storage_error(&error))?;
            if normalize_contact_email(&address.address).ok().as_deref() == Some(normalized_address)
            {
                return Ok(Some(address));
            }
        }
        Ok(None)
    }
}

fn merge_history_entry(
    history: &mut HashMap<String, (u32, Option<String>)>,
    raw_address: &str,
    count: i64,
    last_seen_at: Option<&str>,
) {
    let Ok(normalized) = normalize_contact_email(raw_address) else {
        return;
    };
    let entry = history.entry(normalized).or_insert((0_u32, None));
    entry.0 = entry
        .0
        .saturating_add(u32::try_from(count).unwrap_or(u32::MAX));
    if let Some(seen) = last_seen_at
        && entry.1.as_deref().is_none_or(|prev| seen > prev)
    {
        entry.1 = Some(seen.to_owned());
    }
}

use crate::*;

impl MailboxStore {
    /// 新增或更新 S/MIME/OpenPGP 密钥元数据。
    ///
    /// # Errors
    ///
    /// 当账户不存在、邮箱/指纹非法或写入失败时返回错误。
    pub fn upsert_crypto_key(&self, key: &CryptoKeyRecord) -> AppResult<()> {
        validate_crypto_key(key)?;
        self.conn
            .execute(
                "
                INSERT INTO crypto_keys (
                    id, account_id, identity_id, contact_id, email, normalized_email,
                    kind, fingerprint, display_name, not_before_epoch_secs,
                    not_after_epoch_secs, can_sign, can_encrypt, has_private_key,
                    trust_level, public_material_ref, private_material_ref, rev
                )
                VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18)
                ON CONFLICT(id) DO UPDATE SET
                    identity_id = excluded.identity_id,
                    contact_id = excluded.contact_id,
                    email = excluded.email,
                    normalized_email = excluded.normalized_email,
                    kind = excluded.kind,
                    fingerprint = excluded.fingerprint,
                    display_name = excluded.display_name,
                    not_before_epoch_secs = excluded.not_before_epoch_secs,
                    not_after_epoch_secs = excluded.not_after_epoch_secs,
                    can_sign = excluded.can_sign,
                    can_encrypt = excluded.can_encrypt,
                    has_private_key = excluded.has_private_key,
                    trust_level = excluded.trust_level,
                    public_material_ref = excluded.public_material_ref,
                    private_material_ref = excluded.private_material_ref,
                    rev = excluded.rev,
                    updated_at = CURRENT_TIMESTAMP
                ",
                params![
                    key.id.to_string(),
                    key.account_id.to_string(),
                    key.identity_id.map(|id| id.to_string()),
                    key.contact_id.map(|id| id.to_string()),
                    &key.email,
                    normalize_contact_email(&key.email)?,
                    key.kind.as_str(),
                    &key.fingerprint,
                    key.display_name.as_deref(),
                    key.not_before_epoch_secs,
                    key.not_after_epoch_secs,
                    sqlite_bool(key.can_sign),
                    sqlite_bool(key.can_encrypt),
                    sqlite_bool(key.has_private_key),
                    key.trust_level.as_str(),
                    key.public_material_ref.as_deref(),
                    key.private_material_ref.as_deref(),
                    key.rev,
                ],
            )
            .map_err(|error| storage_error(&error))?;
        Ok(())
    }

    /// 列出账户的 S/MIME/OpenPGP 密钥元数据。
    ///
    /// # Errors
    ///
    /// 当查询失败时返回错误。
    pub fn list_crypto_keys(
        &self,
        account_id: mailbox_core::AccountId,
    ) -> AppResult<Vec<CryptoKeyRecord>> {
        let mut statement = self
            .conn
            .prepare(
                "
                SELECT id, account_id, identity_id, contact_id, email, kind,
                    fingerprint, display_name, not_before_epoch_secs,
                    not_after_epoch_secs, can_sign, can_encrypt, has_private_key,
                    trust_level, public_material_ref, private_material_ref, rev
                FROM crypto_keys
                WHERE account_id = ?1
                ORDER BY email COLLATE NOCASE, kind, fingerprint
                ",
            )
            .map_err(|error| storage_error(&error))?;
        let rows = statement
            .query_map([account_id.to_string()], crypto_key_from_row)
            .map_err(|error| storage_error(&error))?;
        rows.collect::<Result<Vec<_>, _>>()
            .map_err(|error| storage_error(&error))
    }

    /// 更新密钥信任级别。
    ///
    /// # Errors
    ///
    /// 当密钥不存在或写入失败时返回错误。
    pub fn update_crypto_key_trust(
        &self,
        key_id: mailbox_core::CryptoKeyId,
        trust_level: CryptoTrustLevel,
    ) -> AppResult<()> {
        let changed = self
            .conn
            .execute(
                "
                UPDATE crypto_keys
                SET trust_level = ?1, rev = rev + 1, updated_at = CURRENT_TIMESTAMP
                WHERE id = ?2
                ",
                (trust_level.as_str(), key_id.to_string()),
            )
            .map_err(|error| storage_error(&error))?;
        if changed == 0 {
            return Err(AppError::NotFound {
                code: "CRYPTO_KEY_NOT_FOUND".to_owned(),
                message: "crypto key not found".to_owned(),
            });
        }
        Ok(())
    }

    /// 查询收件人是否有可信可加密密钥。
    ///
    /// # Errors
    ///
    /// 当邮箱非法或查询失败时返回错误。
    pub fn recipient_crypto_capability(
        &self,
        account_id: mailbox_core::AccountId,
        email: &str,
    ) -> AppResult<Option<CryptoKeyRecord>> {
        let normalized = normalize_contact_email(email)?;
        self.conn
            .query_row(
                "
                SELECT id, account_id, identity_id, contact_id, email, kind,
                    fingerprint, display_name, not_before_epoch_secs,
                    not_after_epoch_secs, can_sign, can_encrypt, has_private_key,
                    trust_level, public_material_ref, private_material_ref, rev
                FROM crypto_keys
                WHERE account_id = ?1
                    AND normalized_email = ?2
                    AND can_encrypt = 1
                    AND trust_level = 'trusted'
                    AND (not_after_epoch_secs IS NULL OR not_after_epoch_secs > strftime('%s','now'))
                ORDER BY has_private_key DESC, kind, fingerprint
                LIMIT 1
                ",
                (account_id.to_string(), normalized),
                crypto_key_from_row,
            )
            .optional()
            .map_err(|error| storage_error(&error))
    }
}

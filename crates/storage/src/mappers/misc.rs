use super::*;

pub(crate) fn temp_address_from_row(
    row: &rusqlite::Row<'_>,
) -> rusqlite::Result<TempMailLocalAddress> {
    Ok(TempMailLocalAddress {
        id: parse_uuid_column(row, 0)?,
        address: row.get(1)?,
        domain: row.get(2)?,
        remote_id: row.get(3)?,
        label: row.get(4)?,
        created_epoch_secs: row.get(5)?,
    })
}

pub(crate) fn io_storage_error(error: &std::io::Error) -> AppError {
    AppError::Storage {
        code: "IO_ERROR".to_owned(),
        message: error.to_string(),
        retryable: false,
    }
}

pub(crate) fn parse_uuid_column(
    row: &rusqlite::Row<'_>,
    column: usize,
) -> rusqlite::Result<uuid::Uuid> {
    let value: String = row.get(column)?;
    uuid::Uuid::parse_str(&value).map_err(|error| {
        rusqlite::Error::FromSqlConversionFailure(
            column,
            rusqlite::types::Type::Text,
            Box::new(error),
        )
    })
}

pub(crate) fn parse_optional_uuid_column(
    row: &rusqlite::Row<'_>,
    column: usize,
) -> rusqlite::Result<Option<uuid::Uuid>> {
    let value: Option<String> = row.get(column)?;
    value
        .map(|raw| {
            uuid::Uuid::parse_str(&raw).map_err(|error| {
                rusqlite::Error::FromSqlConversionFailure(
                    column,
                    rusqlite::types::Type::Text,
                    Box::new(error),
                )
            })
        })
        .transpose()
}

#[cfg(feature = "sqlcipher")]
pub(crate) fn apply_cipher_key(conn: &Connection, passphrase: &str) -> AppResult<()> {
    validate_passphrase(passphrase)?;
    ensure_sqlcipher_available(conn)?;
    conn.execute_batch(&format!(
        "PRAGMA key = {};",
        sqlite_string_literal(passphrase)
    ))
    .map_err(|error| storage_error(&error))?;
    conn.pragma_update(None, "temp_store", "MEMORY")
        .map_err(|error| storage_error(&error))?;
    verify_database_readable(conn)
}

#[cfg(feature = "sqlcipher")]
pub(crate) fn ensure_sqlcipher_available(conn: &Connection) -> AppResult<()> {
    let version = conn.query_row("PRAGMA cipher_version", [], |row| row.get::<_, String>(0));
    match version {
        Ok(_) => Ok(()),
        Err(rusqlite::Error::QueryReturnedNoRows) => Err(sqlcipher_unavailable_error()),
        Err(error) => Err(storage_error(&error)),
    }
}

#[cfg(feature = "sqlcipher")]
pub(crate) fn verify_database_readable(conn: &Connection) -> AppResult<()> {
    conn.query_row("SELECT count(*) FROM sqlite_master", [], |row| {
        row.get::<_, u32>(0)
    })
    .map(|_| ())
    .map_err(|error| storage_error(&error))
}

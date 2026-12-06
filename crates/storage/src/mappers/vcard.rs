use super::*;

pub(crate) fn empty_import_result() -> ContactImportResult {
    ContactImportResult {
        imported_count: 0,
        imported_ids: Vec::new(),
        skipped_conflict_count: 0,
        failed_count: 0,
        failures: Vec::new(),
    }
}

pub(crate) fn parse_vcard_records(
    account_id: mailbox_core::AccountId,
    input: &str,
) -> Vec<Result<ContactRecord, String>> {
    let mut cards = Vec::new();
    let mut current = Vec::new();
    let mut in_card = false;
    for line in unfold_vcard_lines(input) {
        if line.eq_ignore_ascii_case("BEGIN:VCARD") {
            current.clear();
            in_card = true;
        } else if line.eq_ignore_ascii_case("END:VCARD") {
            if in_card {
                cards.push(parse_vcard_record(account_id, &current));
            }
            in_card = false;
        } else if in_card {
            current.push(line);
        }
    }
    if cards.is_empty() {
        cards.push(Err("vCard contains no cards".to_owned()));
    }
    cards
}

pub(crate) fn unfold_vcard_lines(input: &str) -> Vec<String> {
    let mut lines = Vec::<String>::new();
    for raw in input.lines() {
        let line = raw.trim_end_matches('\r');
        if line.starts_with(' ') || line.starts_with('\t') {
            if let Some(previous) = lines.last_mut() {
                previous.push_str(line.trim_start());
            }
        } else {
            lines.push(line.to_owned());
        }
    }
    lines
}

pub(crate) fn parse_vcard_record(
    account_id: mailbox_core::AccountId,
    lines: &[String],
) -> Result<ContactRecord, String> {
    let contact_id = uuid::Uuid::new_v4();
    let mut version = None;
    let mut display_name = None;
    let mut family_name = None;
    let mut given_name = None;
    let mut organization = None;
    let mut title = None;
    let mut notes = None;
    let mut emails = Vec::new();
    let mut phones = Vec::new();
    for line in lines {
        let Some((name_and_params, value)) = line.split_once(':') else {
            continue;
        };
        let mut parts = name_and_params.split(';');
        let name = parts.next().unwrap_or_default().to_ascii_uppercase();
        let params = parts.collect::<Vec<_>>();
        match name.as_str() {
            "VERSION" => version = Some(value.trim().to_owned()),
            "FN" => display_name = Some(unescape_vcard_value(value)),
            "N" => {
                let mut name_parts = value.split(';');
                family_name = name_parts.next().map(unescape_vcard_value);
                given_name = name_parts.next().map(unescape_vcard_value);
            }
            "EMAIL" => emails.push(ContactEmail {
                id: uuid::Uuid::new_v4(),
                contact_id,
                address: unescape_vcard_value(value),
                kind: email_kind_from_vcard_params(&params),
                is_primary: emails.is_empty(),
            }),
            "TEL" => phones.push(ContactPhone {
                id: uuid::Uuid::new_v4(),
                contact_id,
                number: unescape_vcard_value(value),
                kind: phone_kind_from_vcard_params(&params),
            }),
            "ORG" => organization = Some(unescape_vcard_value(value)),
            "TITLE" => title = Some(unescape_vcard_value(value)),
            "NOTE" => notes = Some(unescape_vcard_value(value)),
            _ => {}
        }
    }
    match version.as_deref() {
        Some("3.0" | "4.0") => {}
        Some(other) => return Err(format!("unsupported vCard version: {other}")),
        None => return Err("vCard missing VERSION".to_owned()),
    }
    let display_name = display_name
        .or_else(|| {
            [given_name.as_deref(), family_name.as_deref()]
                .into_iter()
                .flatten()
                .collect::<Vec<_>>()
                .join(" ")
                .trim()
                .to_owned()
                .into()
        })
        .filter(|value| !value.trim().is_empty())
        .or_else(|| emails.first().map(|email| email.address.clone()))
        .ok_or_else(|| "vCard missing FN and EMAIL".to_owned())?;
    Ok(ContactRecord {
        contact: Contact {
            id: contact_id,
            account_id,
            sort_key: display_name.to_ascii_lowercase(),
            display_name,
            family_name: family_name.filter(|value| !value.is_empty()),
            given_name: given_name.filter(|value| !value.is_empty()),
            source: ContactSource::Imported,
            organization: organization.filter(|value| !value.is_empty()),
            title: title.filter(|value| !value.is_empty()),
            notes: notes.filter(|value| !value.is_empty()),
            vip: false,
            is_deleted: false,
            rev: 1,
        },
        emails,
        phones,
    })
}

pub(crate) fn email_kind_from_vcard_params(params: &[&str]) -> ContactEmailKind {
    if params
        .iter()
        .any(|param| param.to_ascii_uppercase().contains("WORK"))
    {
        ContactEmailKind::Work
    } else if params
        .iter()
        .any(|param| param.to_ascii_uppercase().contains("HOME"))
    {
        ContactEmailKind::Home
    } else {
        ContactEmailKind::Other
    }
}

pub(crate) fn phone_kind_from_vcard_params(params: &[&str]) -> ContactPhoneKind {
    if params
        .iter()
        .any(|param| param.to_ascii_uppercase().contains("CELL"))
    {
        ContactPhoneKind::Mobile
    } else if params
        .iter()
        .any(|param| param.to_ascii_uppercase().contains("WORK"))
    {
        ContactPhoneKind::Work
    } else if params
        .iter()
        .any(|param| param.to_ascii_uppercase().contains("HOME"))
    {
        ContactPhoneKind::Home
    } else {
        ContactPhoneKind::Other
    }
}

pub(crate) fn render_vcard_record(record: &ContactRecord) -> String {
    let mut output = String::new();
    output.push_str("BEGIN:VCARD\r\nVERSION:3.0\r\n");
    output.push_str("FN:");
    output.push_str(&escape_vcard_value(&record.contact.display_name));
    output.push_str("\r\nN:");
    output.push_str(&escape_vcard_value(
        record.contact.family_name.as_deref().unwrap_or_default(),
    ));
    output.push(';');
    output.push_str(&escape_vcard_value(
        record.contact.given_name.as_deref().unwrap_or_default(),
    ));
    output.push_str(";;;\r\n");
    for email in &record.emails {
        output.push_str("EMAIL;TYPE=");
        output.push_str(match email.kind {
            ContactEmailKind::Work => "WORK",
            ContactEmailKind::Home => "HOME",
            ContactEmailKind::Other => "OTHER",
        });
        output.push(':');
        output.push_str(&escape_vcard_value(&email.address));
        output.push_str("\r\n");
    }
    for phone in &record.phones {
        output.push_str("TEL;TYPE=");
        output.push_str(match phone.kind {
            ContactPhoneKind::Work => "WORK",
            ContactPhoneKind::Home => "HOME",
            ContactPhoneKind::Mobile => "CELL",
            ContactPhoneKind::Other => "OTHER",
        });
        output.push(':');
        output.push_str(&escape_vcard_value(&phone.number));
        output.push_str("\r\n");
    }
    if let Some(organization) = &record.contact.organization {
        output.push_str("ORG:");
        output.push_str(&escape_vcard_value(organization));
        output.push_str("\r\n");
    }
    if let Some(title) = &record.contact.title {
        output.push_str("TITLE:");
        output.push_str(&escape_vcard_value(title));
        output.push_str("\r\n");
    }
    if let Some(notes) = &record.contact.notes {
        output.push_str("NOTE:");
        output.push_str(&escape_vcard_value(notes));
        output.push_str("\r\n");
    }
    output.push_str("END:VCARD\r\n");
    output
}

pub(crate) fn escape_vcard_value(value: &str) -> String {
    value
        .replace('\\', "\\\\")
        .replace('\n', "\\n")
        .replace(';', "\\;")
        .replace(',', "\\,")
}

pub(crate) fn unescape_vcard_value(value: &str) -> String {
    value
        .replace("\\n", "\n")
        .replace("\\N", "\n")
        .replace("\\;", ";")
        .replace("\\,", ",")
        .replace("\\\\", "\\")
}

pub(crate) fn validate_contact_email(address: &str) -> AppResult<()> {
    let trimmed = address.trim();
    let parts = trimmed.split('@').collect::<Vec<_>>();
    if parts.len() != 2
        || parts[0].is_empty()
        || parts[1].is_empty()
        || parts[1].starts_with('.')
        || parts[1].ends_with('.')
    {
        return Err(AppError::validation(
            "CONTACT_EMAIL_INVALID",
            format!("invalid contact email: {address}"),
        ));
    }
    Ok(())
}

pub(crate) fn normalize_contact_email(address: &str) -> AppResult<String> {
    validate_contact_email(address)?;
    let trimmed = address.trim().to_ascii_lowercase();
    let Some((local, domain)) = trimmed.split_once('@') else {
        return Err(AppError::validation(
            "CONTACT_EMAIL_INVALID",
            format!("invalid contact email: {address}"),
        ));
    };
    let local = local.split_once('+').map_or(local, |(base, _)| base);
    Ok(format!("{local}@{domain}"))
}

pub(crate) fn contact_sort_key(contact: &Contact) -> String {
    if contact.sort_key.trim().is_empty() {
        contact.display_name.trim().to_ascii_lowercase()
    } else {
        contact.sort_key.trim().to_owned()
    }
}

pub(crate) fn insert_contact_emails(
    tx: &rusqlite::Transaction<'_>,
    record: &ContactRecord,
) -> AppResult<()> {
    let primary_id = record
        .emails
        .iter()
        .find(|email| email.is_primary)
        .or_else(|| record.emails.first())
        .map(|email| email.id);
    for email in &record.emails {
        tx.execute(
            "
            INSERT INTO contact_emails (
                id, contact_id, address, normalized_address, kind, is_primary
            )
            VALUES (?1, ?2, ?3, ?4, ?5, ?6)
            ",
            (
                email.id.to_string(),
                record.contact.id.to_string(),
                email.address.trim(),
                normalize_contact_email(&email.address)?,
                email.kind.as_str(),
                sqlite_bool(primary_id == Some(email.id)),
            ),
        )
        .map_err(|error| storage_error(&error))?;
    }
    Ok(())
}

pub(crate) fn insert_contact_phones(
    tx: &rusqlite::Transaction<'_>,
    record: &ContactRecord,
) -> AppResult<()> {
    for phone in &record.phones {
        tx.execute(
            "
            INSERT INTO contact_phones (id, contact_id, number, kind)
            VALUES (?1, ?2, ?3, ?4)
            ",
            (
                phone.id.to_string(),
                record.contact.id.to_string(),
                phone.number.trim(),
                phone.kind.as_str(),
            ),
        )
        .map_err(|error| storage_error(&error))?;
    }
    Ok(())
}

pub(crate) fn update_contact_deleted(
    conn: &Connection,
    contact_id: mailbox_core::ContactId,
    is_deleted: bool,
) -> AppResult<()> {
    let changed = conn
        .execute(
            "
            UPDATE contacts
            SET is_deleted = ?1, rev = rev + 1, updated_at = CURRENT_TIMESTAMP
            WHERE id = ?2
            ",
            (sqlite_bool(is_deleted), contact_id.to_string()),
        )
        .map_err(|error| storage_error(&error))?;
    if changed == 0 {
        Err(contact_not_found(contact_id))
    } else {
        Ok(())
    }
}

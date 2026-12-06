use super::*;

pub(crate) fn parse_icalendar_invite(
    account_id: mailbox_core::AccountId,
    input: &str,
) -> AppResult<(String, CalendarEvent)> {
    let lines = unfold_vcard_lines(input);
    let method = lines
        .iter()
        .find_map(|line| property_value(line, "METHOD"))
        .unwrap_or("REQUEST")
        .to_ascii_uppercase();
    let mut in_event = false;
    let mut uid = None;
    let mut title = None;
    let mut start = None;
    let mut end = None;
    let mut location = None;
    let mut description = None;
    let mut attendees = Vec::new();
    for line in lines {
        if line.eq_ignore_ascii_case("BEGIN:VEVENT") {
            in_event = true;
            continue;
        }
        if line.eq_ignore_ascii_case("END:VEVENT") {
            break;
        }
        if !in_event {
            continue;
        }
        if let Some(value) = property_value(&line, "UID") {
            uid = Some(value.to_owned());
        } else if let Some(value) = property_value(&line, "SUMMARY") {
            title = Some(unescape_vcard_value(value));
        } else if let Some(value) = property_value(&line, "DTSTART") {
            start = Some(parse_utc_ical_datetime(value)?);
        } else if let Some(value) = property_value(&line, "DTEND") {
            end = Some(parse_utc_ical_datetime(value)?);
        } else if let Some(value) = property_value(&line, "LOCATION") {
            location = Some(unescape_vcard_value(value));
        } else if let Some(value) = property_value(&line, "DESCRIPTION") {
            description = Some(unescape_vcard_value(value));
        } else if property_name(&line) == "ATTENDEE"
            && let Some((name_and_params, value)) = line.split_once(':')
        {
            attendees.push(EmailAddress {
                display_name: cn_param(name_and_params),
                address: value.trim_start_matches("mailto:").to_owned(),
            });
        }
    }
    let uid = uid.ok_or_else(|| AppError::validation("ICAL_UID_REQUIRED", "VEVENT missing UID"))?;
    let start = start
        .ok_or_else(|| AppError::validation("ICAL_DTSTART_REQUIRED", "VEVENT missing DTSTART"))?;
    let end =
        end.ok_or_else(|| AppError::validation("ICAL_DTEND_REQUIRED", "VEVENT missing DTEND"))?;
    let title = title.unwrap_or_else(|| "(No title)".to_owned());
    let event_id = uuid::Uuid::new_v5(&uuid::Uuid::NAMESPACE_URL, uid.as_bytes());
    Ok((
        method,
        CalendarEvent {
            id: event_id,
            account_id,
            title,
            start_epoch_secs: start,
            end_epoch_secs: end,
            all_day: false,
            timezone: "UTC".to_owned(),
            location,
            description,
            attendees,
            reminders: Vec::new(),
            rrule: None,
            rev: 1,
        },
    ))
}

pub(crate) fn property_name(line: &str) -> String {
    line.split([';', ':'])
        .next()
        .unwrap_or_default()
        .to_ascii_uppercase()
}

pub(crate) fn property_value<'a>(line: &'a str, name: &str) -> Option<&'a str> {
    if property_name(line) == name {
        line.split_once(':').map(|(_, value)| value)
    } else {
        None
    }
}

pub(crate) fn cn_param(name_and_params: &str) -> Option<String> {
    name_and_params.split(';').find_map(|part| {
        part.strip_prefix("CN=")
            .map(unescape_vcard_value)
            .filter(|value| !value.trim().is_empty())
    })
}

pub(crate) fn parse_utc_ical_datetime(value: &str) -> AppResult<i64> {
    let value = value.trim();
    if value.len() != 16 || !value.ends_with('Z') {
        return Err(AppError::validation(
            "ICAL_DATETIME_UNSUPPORTED",
            format!("unsupported iCalendar datetime: {value}"),
        ));
    }
    let year = parse_i32_slice(value, 0, 4)?;
    let month = parse_i32_slice(value, 4, 6)?;
    let day = parse_i32_slice(value, 6, 8)?;
    let hour = parse_i32_slice(value, 9, 11)?;
    let minute = parse_i32_slice(value, 11, 13)?;
    let second = parse_i32_slice(value, 13, 15)?;
    let days = days_from_civil(year, month, day);
    Ok(days * 86_400 + i64::from(hour * 3_600 + minute * 60 + second))
}

pub(crate) fn parse_i32_slice(value: &str, start: usize, end: usize) -> AppResult<i32> {
    value[start..end].parse::<i32>().map_err(|error| {
        AppError::validation(
            "ICAL_DATETIME_INVALID",
            format!("invalid iCalendar datetime: {error}"),
        )
    })
}

pub(crate) fn days_from_civil(year: i32, month: i32, day: i32) -> i64 {
    let year = year - i32::from(month <= 2);
    let era = if year >= 0 { year } else { year - 399 } / 400;
    let yoe = year - era * 400;
    let month_adjusted = month + if month > 2 { -3 } else { 9 };
    let doy = (153 * month_adjusted + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    i64::from(era * 146_097 + doe - 719_468)
}

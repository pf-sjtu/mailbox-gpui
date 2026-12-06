pub(super) fn matches_terms(query: &str, fields: &[&str]) -> bool {
    let fields: Vec<_> = fields.iter().map(|field| field.to_lowercase()).collect();
    query.split_whitespace().all(|term| {
        let term = term.to_lowercase();
        fields.iter().any(|field| field.contains(&term))
    })
}

pub(super) fn valid_email(email: &str) -> bool {
    !email.chars().any(char::is_whitespace)
        && email.split_once('@').is_some_and(|(local, domain)| {
            !local.is_empty()
                && !domain.contains('@')
                && domain.contains('.')
                && !domain.starts_with('.')
                && !domain.ends_with('.')
        })
}

pub(super) fn host_port(host: &str, port: &str) -> Result<Option<u16>, ()> {
    match (host.is_empty(), port.is_empty()) {
        (true, true) => Ok(None),
        (false, false) => port
            .parse::<u16>()
            .ok()
            .filter(|port| *port > 0)
            .map(Some)
            .ok_or(()),
        _ => Err(()),
    }
}

pub(super) fn callback_code(input: &str, redirect: &str, state: &str) -> Result<String, ()> {
    let input = input.trim();
    if let Ok(url) = url::Url::parse(input) {
        let expected = url::Url::parse(redirect).map_err(|_| ())?;
        let mut actual = url.clone();
        actual.set_query(None);
        if actual != expected
            || url
                .query_pairs()
                .find(|(key, _)| key == "state")
                .is_none_or(|(_, value)| value != state)
        {
            return Err(());
        }
        return url
            .query_pairs()
            .find(|(key, _)| key == "code")
            .map(|(_, value)| value.into_owned())
            .filter(|value| !value.trim().is_empty())
            .ok_or(());
    }
    if input.is_empty() || input.contains("://") || input.chars().any(char::is_whitespace) {
        return Err(());
    }
    Ok(input.to_owned())
}

pub(super) fn heat_level(count: u32, max: u32) -> u8 {
    let scaled = (u64::from(count) * 5).div_ceil(u64::from(max.max(1)));
    u8::try_from(scaled.min(5)).unwrap_or(5)
}

pub(super) fn protocol_id(raw: &str) -> &str {
    match raw {
        "ImapSmtp" | "imap_smtp" => "imap",
        "Pop3Smtp" | "pop3_smtp" => "pop3",
        "Exchange" | "exchange" => "ews",
        value => value,
    }
}

pub(super) fn calendar_days(
    end: chrono::NaiveDate,
    rows: impl IntoIterator<Item = (chrono::NaiveDate, u32)>,
) -> Vec<(chrono::NaiveDate, u32)> {
    let counts: std::collections::HashMap<_, _> = rows.into_iter().collect();
    (0..30)
        .rev()
        .filter_map(|offset| end.checked_sub_days(chrono::Days::new(offset)))
        .map(|day| (day, counts.get(&day).copied().unwrap_or_default()))
        .collect()
}

#[cfg(test)]
#[path = "logic_tests.rs"]
mod tests;

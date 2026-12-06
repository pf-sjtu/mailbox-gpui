const MIB: u64 = 1024 * 1024;
const GIB: u64 = 1024 * MIB;

pub(super) fn display_bytes(bytes: u64) -> String {
    let (scale, unit) = if bytes >= GIB {
        (GIB, "GiB")
    } else if bytes >= MIB {
        (MIB, "MiB")
    } else if bytes >= 1024 {
        (1024, "KiB")
    } else {
        return format!("{bytes} B");
    };
    let scale = u128::from(scale);
    let tenths = (u128::from(bytes) * 10 + scale / 2) / scale;
    format!("{}.{} {unit}", tenths / 10, tenths % 10)
}

pub(super) fn format_quota(bytes: u64) -> String {
    if bytes == 0 {
        "0".to_owned()
    } else if bytes.is_multiple_of(GIB) {
        format!("{} GiB", bytes / GIB)
    } else if bytes.is_multiple_of(MIB) {
        format!("{} MiB", bytes / MIB)
    } else {
        format!("{bytes} B")
    }
}

pub(super) fn parse_quota(value: &str) -> Option<u64> {
    let mut parts = value.split_whitespace();
    let amount = parts.next()?.parse::<u64>().ok()?;
    let multiplier = match parts.next().map(str::to_ascii_lowercase).as_deref() {
        None if amount == 0 => 1,
        Some("b") => 1,
        Some("mib") => MIB,
        Some("gib") => GIB,
        Some("mb") => 1_000_000,
        Some("gb") => 1_000_000_000,
        _ => return None,
    };
    if parts.next().is_some() {
        return None;
    }
    amount.checked_mul(multiplier)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_existing_quota_can_be_saved_without_changing_bytes() {
        for bytes in [0, 512 * MIB, 2 * GIB, 2 * GIB + 1, u64::MAX] {
            assert_eq!(parse_quota(&format_quota(bytes)), Some(bytes));
        }
        assert_eq!(parse_quota(" 2 GiB "), Some(2 * GIB));
        assert_eq!(parse_quota("250 MB"), Some(250_000_000));
        assert_eq!(parse_quota("1 GB"), Some(1_000_000_000));
        assert_eq!(parse_quota("7 B"), Some(7));
        assert_eq!(parse_quota("1"), None);
        assert_eq!(parse_quota("1 KB"), None);
        assert_eq!(parse_quota("18446744073709551615 GiB"), None);
        for text in ["", "2", "-1 MiB", "2 GiB junk", "18446744073709551615 GiB"] {
            assert_eq!(parse_quota(text), None);
        }
    }

    #[test]
    fn usage_is_scaled_without_a_unitless_number() {
        assert_eq!(display_bytes(0), "0 B");
        assert_eq!(display_bytes(1023), "1023 B");
        assert_eq!(display_bytes(1024), "1.0 KiB");
        assert_eq!(display_bytes(MIB + MIB / 4), "1.3 MiB");
        assert_eq!(display_bytes(GIB + GIB / 2), "1.5 GiB");
        assert_eq!(display_bytes(16_533), "16.1 KiB");
        assert_eq!(display_bytes(884_736), "864.0 KiB");
        assert_eq!(display_bytes(MIB), "1.0 MiB");
        assert_eq!(display_bytes(2 * GIB), "2.0 GiB");
    }
}

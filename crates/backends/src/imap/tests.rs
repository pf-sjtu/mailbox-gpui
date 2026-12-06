use super::*;

#[test]
fn detects_imap_proto_takewhile_parse_dump() {
    let raw = r#"io: Error(Error { input: [42, 32], code: TakeWhile1 }) during parsing of "* 461 FETCH (UID 505 FLAGS (\Seen) ENVELOPE ..."#;
    assert!(is_imap_response_parse_error(raw));
    let msg = truncate_imap_error_message(raw);
    assert!(msg.chars().count() <= 181);
}

#[test]
fn normal_imap_error_is_not_misclassified_as_parse() {
    assert!(!is_imap_response_parse_error(
        "NO [AUTHENTICATIONFAILED] invalid"
    ));
}

#[test]
fn splits_uid_range_and_list_for_parse_retry() {
    assert_eq!(
        split_uid_set("100:103"),
        Some(("100:101".to_owned(), "102:103".to_owned()))
    );
    assert_eq!(
        split_uid_set("10:11"),
        Some(("10:10".to_owned(), "11:11".to_owned()))
    );
    assert_eq!(split_uid_set("42"), None);
    assert_eq!(
        split_uid_set("1,3,5,7"),
        Some(("1,3".to_owned(), "5,7".to_owned()))
    );
    assert_eq!(
        split_uid_set("9,10"),
        Some(("9".to_owned(), "10".to_owned()))
    );
}

#[test]
fn app_parse_error_code_matches_helper() {
    let err = AppError::Network {
        code: "IMAP_RESPONSE_PARSE_FAILED".to_owned(),
        message: "x".to_owned(),
        retryable: true,
    };
    assert!(is_app_imap_parse_error(&err));
    let other = AppError::Network {
        code: "IMAP_COMMAND_FAILED".to_owned(),
        message: "x".to_owned(),
        retryable: true,
    };
    assert!(!is_app_imap_parse_error(&other));
}

#[test]
fn quotes_mailbox_names_with_escapes() {
    assert_eq!(quote_mailbox("INBOX"), "\"INBOX\"");
    assert_eq!(quote_mailbox("Work/2026"), "\"Work/2026\"");
    assert_eq!(quote_mailbox("a\"b\\c"), "\"a\\\"b\\\\c\"");
}

#[test]
fn sequence_page_fetches_newest_messages_first() {
    assert_eq!(
        sequence_page(100, 0, 20).expect("page"),
        Some("81:100".to_owned())
    );
    assert_eq!(
        sequence_page(100, 1, 20).expect("page"),
        Some("61:80".to_owned())
    );
    assert_eq!(
        sequence_page(12, 0, 20).expect("page"),
        Some("1:12".to_owned())
    );
    assert_eq!(sequence_page(12, 1, 20).expect("page"), None);
}

#[test]
fn imap_flag_rejects_non_atom_values() {
    assert!(validate_imap_flag("\\Seen").is_ok());
    assert!(validate_imap_flag("$Junk").is_ok());
    assert!(validate_imap_flag("\\Seen \\Flagged").is_err());
    assert!(validate_imap_flag("(\\Seen)").is_err());
}

#[test]
fn infers_copied_uid_only_when_uidnext_advances_by_one() {
    assert_eq!(
        infer_copied_uid(Some(42), Some(9), Some(43), Some(9)),
        Some(42)
    );
    assert_eq!(infer_copied_uid(Some(42), Some(9), Some(44), Some(9)), None);
    assert_eq!(
        infer_copied_uid(Some(42), Some(9), Some(43), Some(10)),
        None
    );
    assert_eq!(infer_copied_uid(Some(0), Some(9), Some(1), Some(9)), None);
    assert_eq!(infer_copied_uid(None, Some(9), Some(43), Some(9)), None);
}

#[test]
fn replaces_old_draft_uid_only_when_uidvalidity_matches() {
    assert!(should_replace_imap_uid(10, 11, Some(9), Some(9)));
    assert!(!should_replace_imap_uid(10, 10, Some(9), Some(9)));
    assert!(!should_replace_imap_uid(0, 11, Some(9), Some(9)));
    assert!(!should_replace_imap_uid(10, 11, Some(9), Some(10)));
    assert!(!should_replace_imap_uid(10, 11, None, Some(9)));
    assert!(!should_replace_imap_uid(10, 11, Some(0), Some(0)));
}

#[test]
fn imap_move_prefers_native_move_and_requires_safe_fallback() {
    assert_eq!(
        plan_imap_move_method(true, true).expect("MOVE wins"),
        ImapMoveMethod::UidMove
    );
    assert_eq!(
        plan_imap_move_method(false, true).expect("UIDPLUS fallback"),
        ImapMoveMethod::CopyUidExpunge
    );
    assert!(plan_imap_move_method(false, false).is_err());
    assert!(require_imap_uidplus(true).is_ok());
    assert!(require_imap_uidplus(false).is_err());
}

#[test]
fn rfc2047_decodes_base64_utf8_subjects() {
    // 5Lqk5aSn6YKu5Lu257O757uf = "交大邮件系统"
    assert_eq!(
        decode_rfc2047("=?UTF-8?B?5Lqk5aSn6YKu5Lu257O757uf?="),
        "交大邮件系统"
    );
}

#[test]
fn rfc2047_preserves_plain_segments_and_drops_linear_whitespace_between_words() {
    // 5L2g5aW9 = "你好", 5ZOl5a2Q = "哥子"
    let input = "Re: =?UTF-8?B?5L2g5aW9?==?UTF-8?B?5ZOl5a2Q?=";
    let decoded = decode_rfc2047(input);
    assert_eq!(decoded, "Re: 你好哥子");
}

#[test]
fn rfc2047_leaves_unencoded_text_intact() {
    assert_eq!(decode_rfc2047("plain text subject"), "plain text subject");
}

#[test]
fn rfc2047_preserves_plain_utf8_chinese_without_encoded_words() {
    let s = "你的临时 ChatGPT 登录代码";
    assert_eq!(decode_rfc2047(s), s);
}

#[test]
fn fixes_utf8_mojibake_from_byte_as_char() {
    // 模拟错误实现：UTF-8 字节被当成 Latin-1 char
    let original = "你的 ChatGPT";
    let broken: String = original.as_bytes().iter().map(|&b| b as char).collect();
    assert_ne!(broken, original);
    assert_eq!(fix_utf8_mojibake(&broken), original);
}

#[test]
fn rfc2822_date_epoch_parses_zone_offsets() {
    // 同一时刻的不同时区写法必须解析为同一 epoch（+0800 本地时区）。
    assert_eq!(
        rfc2822_date_epoch("Tue, 1 Apr 2025 10:00:00 +0000"),
        Some(1_743_501_600)
    );
    assert_eq!(
        rfc2822_date_epoch("Tue, 1 Apr 2025 18:00:00 +0800"),
        Some(1_743_501_600)
    );
    assert_eq!(rfc2822_date_epoch(""), None);
    assert_eq!(rfc2822_date_epoch("not a date"), None);
}

#[test]
fn header_date_epoch_reads_date_with_or_without_blank_line() {
    // BODY.PEEK[HEADER] 响应可能缺末尾空行；两种形态都应解析。
    assert_eq!(
        header_date_epoch(b"From: a@b.com\r\nDate: Tue, 1 Apr 2025 10:00:00 +0000\r\n\r\n"),
        Some(1_743_501_600)
    );
    assert_eq!(
        header_date_epoch(b"From: a@b.com\r\nDate: Tue, 1 Apr 2025 10:00:00 +0000\r\n"),
        Some(1_743_501_600)
    );
    assert_eq!(header_date_epoch(b"From: a@b.com\r\n\r\n"), None);
}

#[test]
fn decode_with_charset_handles_multilingual_encodings_losslessly() {
    let (gb_bytes, _, _) = encoding_rs::GB18030.encode("中文测试GB18030");
    assert_eq!(decode_with_charset("GB18030", &gb_bytes), "中文测试GB18030");
    assert_eq!(decode_with_charset("cp936", &gb_bytes), "中文测试GB18030");

    let (big5_bytes, _, _) = encoding_rs::BIG5.encode("繁體中文Big5");
    assert_eq!(decode_with_charset("Big5", &big5_bytes), "繁體中文Big5");

    let (sjis_bytes, _, _) = encoding_rs::SHIFT_JIS.encode("日本語テスト");
    assert_eq!(
        decode_with_charset("Shift_JIS", &sjis_bytes),
        "日本語テスト"
    );

    let (iso2022_bytes, _, _) = encoding_rs::ISO_2022_JP.encode("日本語ISO2022");
    assert_eq!(
        decode_with_charset("ISO-2022-JP", &iso2022_bytes),
        "日本語ISO2022"
    );

    let (euckr_bytes, _, _) = encoding_rs::EUC_KR.encode("한국어테스트");
    assert_eq!(decode_with_charset("EUC-KR", &euckr_bytes), "한국어테스트");

    assert_eq!(decode_with_charset("Windows-1252", &[0x80, 0x96]), "€–");
}

#[test]
fn decode_rfc2047_decodes_multilingual_and_rfc2231_lang_tokens() {
    use base64::Engine as _;

    let (gb_bytes, _, _) = encoding_rs::GB18030.encode("月度财务报表");
    let gb_b64 = base64::engine::general_purpose::STANDARD.encode(gb_bytes.as_ref());
    let encoded_gb = format!("=?GB18030*zh-CN?B?{gb_b64}?=");
    assert_eq!(decode_rfc2047(&encoded_gb), "月度财务报表");

    let (sjis_bytes, _, _) = encoding_rs::SHIFT_JIS.encode("請求書");
    let sjis_b64 = base64::engine::general_purpose::STANDARD.encode(sjis_bytes.as_ref());
    let encoded_sjis = format!("=?Shift_JIS?B?{sjis_b64}?=");
    assert_eq!(decode_rfc2047(&encoded_sjis), "請求書");

    let (big5_bytes, _, _) = encoding_rs::BIG5.encode("通知");
    let big5_b64 = base64::engine::general_purpose::STANDARD.encode(big5_bytes.as_ref());
    let encoded_big5 = format!("=?Big5?B?{big5_b64}?=");
    assert_eq!(decode_rfc2047(&encoded_big5), "通知");
}

#[test]
fn condstore_flag_planner_selects_changedsince_or_single_pass_fallback() {
    assert_eq!(
        plan_condstore_flag_commands(Some(42_000), Some(42_000)),
        vec![
            "UID SEARCH ALL".to_owned(),
            "UID FETCH 1:* (UID FLAGS) (CHANGEDSINCE 42000)".to_owned(),
        ]
    );
    assert_eq!(
        plan_condstore_flag_commands(None, None),
        vec!["UID FETCH 1:* (UID FLAGS)".to_owned()]
    );
    assert_eq!(
        plan_condstore_flag_commands(Some(0), Some(0)),
        vec!["UID FETCH 1:* (UID FLAGS)".to_owned()]
    );
}

//! 文件夹特殊用途识别测试。

use mailbox_core::{
    SpecialUse, infer_special_use, special_use_from_imap_attributes, special_use_from_mailbox_name,
    terminal_folder_name,
};

#[test]
fn imap_special_use_flags_take_priority() {
    let special_use = infer_special_use("Old Sent", "Archive/Sent", ["\\Junk", "\\HasNoChildren"]);

    assert_eq!(special_use, Some(SpecialUse::Junk));
}

#[test]
fn common_english_and_chinese_names_are_recognized() {
    assert_eq!(
        special_use_from_mailbox_name("Sent Messages"),
        Some(SpecialUse::Sent)
    );
    assert_eq!(
        special_use_from_mailbox_name("草稿箱"),
        Some(SpecialUse::Drafts)
    );
    assert_eq!(
        special_use_from_mailbox_name("垃圾邮件"),
        Some(SpecialUse::Junk)
    );
    assert_eq!(
        special_use_from_mailbox_name("Junk Email"),
        Some(SpecialUse::Junk)
    );
    assert_eq!(
        special_use_from_mailbox_name("junkemail"),
        Some(SpecialUse::Junk)
    );
    assert_eq!(
        special_use_from_mailbox_name("Deleted Items"),
        Some(SpecialUse::Trash)
    );
    assert_eq!(
        special_use_from_mailbox_name("[Gmail]/All Mail"),
        Some(SpecialUse::Archive)
    );
}

#[test]
fn imap_attribute_parser_accepts_backslash_and_keyword_forms() {
    assert_eq!(
        special_use_from_imap_attributes(["\\Archive"]),
        Some(SpecialUse::Archive)
    );
    assert_eq!(
        special_use_from_imap_attributes(["$Junk"]),
        Some(SpecialUse::Junk)
    );
}

#[test]
fn terminal_folder_name_is_local_display_only() {
    assert_eq!(terminal_folder_name("Projects/2026/Inbox"), "Inbox");
    assert_eq!(terminal_folder_name("Archive.2025.Sent"), "Sent");
}

#[test]
fn imap_utf7_decodes_common_chinese_folder_names() {
    use mailbox_core::decode_imap_utf7;
    assert_eq!(decode_imap_utf7("&XfJT0ZAB-"), "已发送");
    assert_eq!(decode_imap_utf7("&V4NXPpCuTvY-"), "垃圾邮件");
    assert_eq!(decode_imap_utf7("&XfJSIJZk-"), "已删除");
    // 混合 ASCII 与编码段。
    assert_eq!(decode_imap_utf7("Work/&XfJT0ZAB-"), "Work/已发送");
}

#[test]
fn imap_utf7_handles_literal_amp_and_invalid_input() {
    use mailbox_core::decode_imap_utf7;
    // `&-` 是字面量 `&`。
    assert_eq!(decode_imap_utf7("A&-B"), "A&B");
    // 纯 ASCII 原样返回。
    assert_eq!(decode_imap_utf7("INBOX"), "INBOX");
    // 非法编码段(含非 BASE64 字符 / 无闭合 `-`)整体原样返回,不破坏路径。
    assert_eq!(decode_imap_utf7("&??-"), "&??-");
    assert_eq!(decode_imap_utf7("&XfJT0ZAB"), "&XfJT0ZAB");
}

#[test]
fn decoded_chinese_names_hit_special_use_heuristics() {
    use mailbox_core::decode_imap_utf7;
    assert_eq!(
        special_use_from_mailbox_name(&decode_imap_utf7("&XfJT0ZAB-")),
        Some(SpecialUse::Sent)
    );
    assert_eq!(
        special_use_from_mailbox_name(&decode_imap_utf7("&V4NXPpCuTvY-")),
        Some(SpecialUse::Junk)
    );
}

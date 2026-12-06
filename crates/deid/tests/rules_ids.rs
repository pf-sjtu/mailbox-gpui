//! 规则层表驱动测试（证件/卡号类）。
//!
//! 每类 ≥3 正例 + ≥2 负例；带校验位的类别覆盖「校验失败不上报」。

use mailbox_deid::rules::detect_rules;
use mailbox_deid::types::{Entity, Kind};

/// 在文本中检测并筛出指定类别的实体。
fn scan(text: &str, kind: Kind) -> Vec<Entity> {
    detect_rules(text)
        .into_iter()
        .filter(|e| e.kind == kind)
        .collect()
}

#[test]
fn mobile_phone() {
    for c in ["13800138000", "15912345678", "+86 19876543210"] {
        let hits = scan(&format!("联系电话 {c} 谢谢"), Kind::Phone);
        assert_eq!(hits.len(), 1, "{c}");
        assert_eq!(hits[0].text, c);
        assert!((hits[0].score - 1.0).abs() < f32::EPSILON);
    }
    // 负例：位数错/非法前缀
    for bad in ["12345678901", "1380013800", "138001380000"] {
        assert!(scan(bad, Kind::Phone).is_empty(), "{bad}");
    }
    // 身份证号中的数字片段不得误报手机
    assert!(scan("110101199003077539", Kind::Phone).is_empty());
}

#[test]
fn landline() {
    for c in ["010-12345678", "0755-87654321", "021-55556666"] {
        let hits = scan(&format!("传真 {c}"), Kind::Phone);
        assert_eq!(hits.len(), 1, "{c}");
        assert_eq!(hits[0].text, c);
    }
    assert!(scan("010-123", Kind::Phone).is_empty());
    assert!(scan("1234-56789012", Kind::Phone).is_empty());
}

#[test]
fn email() {
    // (text, expected_span_text)
    let cases: [(&str, &str); 3] = [
        (
            "请联系 alice.w@corp.example.com 详谈",
            "alice.w@corp.example.com",
        ),
        ("发信给 a-b+tag@x.io 即可", "a-b+tag@x.io"),
        ("bob@sub.domain.co.uk", "bob@sub.domain.co.uk"),
    ];
    for (text, want) in cases {
        let hits = scan(text, Kind::Email);
        assert_eq!(hits.len(), 1, "{text}");
        let e = &hits[0];
        assert_eq!(e.text, want);
        // split == local_end == '@' 的字符偏移
        let at_pos = u32::try_from(text.chars().position(|c| c == '@').unwrap()).unwrap();
        assert_eq!(e.split, at_pos, "{text}");
        assert!(e.start < e.split && e.split < e.end);
    }
    assert!(scan("a@b", Kind::Email).is_empty());
    assert!(scan("a@b.c", Kind::Email).is_empty());
    assert!(scan("@b.com", Kind::Email).is_empty());
}

#[test]
fn id_card() {
    for c in [
        "110101199003077539",
        "440524188001010014",
        "320106197711203331",
    ] {
        let hits = scan(&format!("身份证 {c}"), Kind::IdCard);
        assert_eq!(hits.len(), 1, "{c}");
        assert_eq!(hits[0].text, c);
    }
    // 校验位失败不报
    assert!(scan("110101199003077538", Kind::IdCard).is_empty());
    assert!(scan("1101011990030775", Kind::IdCard).is_empty());
}

#[test]
fn bank_card() {
    for c in [
        "6228480402526018153",
        "6222021001091391",
        "6217003810246280",
    ] {
        let hits = scan(&format!("卡号 {c}"), Kind::BankCard);
        assert_eq!(hits.len(), 1, "{c}");
        assert_eq!(hits[0].text, c);
    }
    // Luhn 失败不报
    assert!(scan("6228480402526018154", Kind::BankCard).is_empty());
    assert!(scan("1234567890123456", Kind::BankCard).is_empty());
}

#[test]
fn passport() {
    for c in ["E12345678", "G87654321", "P11223344"] {
        let hits = scan(&format!("护照 {c}"), Kind::Passport);
        assert_eq!(hits.len(), 1, "{c}");
        assert_eq!(hits[0].text, c);
    }
    assert!(scan("E1234567", Kind::Passport).is_empty());
    assert!(scan("E123456789", Kind::Passport).is_empty());
}

#[test]
fn uscc() {
    // 真实样本（腾讯/阿里/百度），校验位通过
    for c in [
        "91440300708461136T",
        "91330100799655058B",
        "91110000802100433B",
    ] {
        let hits = scan(&format!("统一社会信用代码 {c}"), Kind::Uscc);
        assert_eq!(hits.len(), 1, "{c}");
        assert_eq!(hits[0].text, c);
    }
    assert!(scan("91440300708461136X", Kind::Uscc).is_empty());
    assert!(scan("91440300708461136", Kind::Uscc).is_empty());
}

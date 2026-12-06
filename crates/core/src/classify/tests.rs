//! 确定性分类、OTP 提取与多级合并单元测试。

use super::{
    CategoryBucket, CategorySource, ClassifyInput, StoredClassificationState, SubKind,
    classify_message_l0, extract_otp_code, merge_classification,
};

fn base_input<'a>() -> ClassifyInput<'a> {
    ClassifyInput {
        from_address: "sender@example.com",
        subject: "",
        snippet: "",
        headers: &[],
        ..ClassifyInput::default()
    }
}

#[test]
fn extracts_cn_and_en_otp_codes_and_skips_false_positives() {
    assert_eq!(
        extract_otp_code("【某平台】登录验证码", "您的验证码：482910，5分钟内有效。"),
        Some("482910".to_owned())
    );
    assert_eq!(
        extract_otp_code("Verify your sign-in", "Your verification code is 904215."),
        Some("904215".to_owned())
    );
    assert_eq!(
        extract_otp_code("OTP", "Security code: 123-456 for login"),
        Some("123456".to_owned())
    );
    assert_eq!(
        extract_otp_code("Monthly invoice", "Total amount $2026.00 due 2026-05-01"),
        None
    );
    assert_eq!(
        extract_otp_code("Welcome", "Verification code expires soon"),
        None
    );
}

#[test]
fn otp_overrides_list_unsubscribe_header() {
    let headers = vec![(
        "List-Unsubscribe".to_owned(),
        "<https://example.com/unsub>".to_owned(),
    )];
    let mut input = base_input();
    input.subject = "登录验证码";
    input.snippet = "本次动态码 778899，请勿泄露给他人";
    input.headers = &headers;

    let res = classify_message_l0(&input);
    assert_eq!(res.category_bucket, CategoryBucket::Transactional);
    assert_eq!(res.sub_kind, Some(SubKind::Otp));
    assert_eq!(res.extracted_code.as_deref(), Some("778899"));
    assert!(res.hard_priority);
}

#[test]
fn security_vip_and_same_thread_reply_override_list_unsubscribe() {
    let headers = vec![(
        "List-Unsubscribe".to_owned(),
        "<mailto:unsub@example.com>".to_owned(),
    )];

    let mut sec = base_input();
    sec.subject = "Security Alert: New sign-in detected";
    sec.headers = &headers;
    let sec_res = classify_message_l0(&sec);
    assert_eq!(sec_res.category_bucket, CategoryBucket::Priority);
    assert_eq!(sec_res.sub_kind, Some(SubKind::Security));

    let mut vip = base_input();
    vip.subject = "Weekly note";
    vip.is_vip = true;
    vip.headers = &headers;
    let vip_res = classify_message_l0(&vip);
    assert_eq!(vip_res.category_bucket, CategoryBucket::Priority);
    assert!(vip_res.hard_priority);

    let mut reply = base_input();
    reply.subject = "Re: Contract review";
    reply.in_reply_to = Some("<prev@example.com>");
    reply.headers = &headers;
    let reply_res = classify_message_l0(&reply);
    assert_eq!(reply_res.category_bucket, CategoryBucket::Priority);
    assert!(reply_res.hard_priority);
}

#[test]
fn newsletter_bill_shipping_calendar_and_screener_work() {
    let headers = vec![(
        "List-Unsubscribe".to_owned(),
        "<https://news.example.com/u>".to_owned(),
    )];
    let mut news = base_input();
    news.subject = "Weekly Rust Digest";
    news.headers = &headers;
    assert_eq!(
        classify_message_l0(&news).category_bucket,
        CategoryBucket::Newsletter
    );

    let mut bill = base_input();
    bill.subject = "您的电子发票已开具";
    let bill_res = classify_message_l0(&bill);
    assert_eq!(bill_res.category_bucket, CategoryBucket::Transactional);
    assert_eq!(bill_res.sub_kind, Some(SubKind::Bill));

    let mut ship = base_input();
    ship.subject = "Your package is out for delivery";
    let ship_res = classify_message_l0(&ship);
    assert_eq!(ship_res.category_bucket, CategoryBucket::Transactional);
    assert_eq!(ship_res.sub_kind, Some(SubKind::Shipping));

    let mut cal = base_input();
    cal.has_calendar_invite = true;
    let cal_res = classify_message_l0(&cal);
    assert_eq!(cal_res.category_bucket, CategoryBucket::Action);
    assert_eq!(cal_res.sub_kind, Some(SubKind::Calendar));

    let mut unknown = base_input();
    unknown.subject = "Quick hello";
    unknown.is_known_contact = false;
    assert_eq!(
        classify_message_l0(&unknown).category_bucket,
        CategoryBucket::Screener
    );
}

#[test]
fn merge_respects_manual_category_override_against_l0_l1_l2() {
    let existing = StoredClassificationState {
        category_bucket: Some("action".to_owned()),
        sub_kind: None,
        category_source: Some("user".to_owned()),
        category_override: Some("action".to_owned()),
        extracted_code: None,
    };

    for source in [
        CategorySource::L0,
        CategorySource::L1Jev,
        CategorySource::L2Llm,
    ] {
        let merged = merge_classification(
            &existing,
            CategoryBucket::Newsletter,
            None,
            None,
            source,
            false,
        );
        assert_eq!(merged.category_bucket, "action");
        assert_eq!(merged.category_override.as_deref(), Some("action"));
        assert!(!merged.bucket_updated);
    }
}

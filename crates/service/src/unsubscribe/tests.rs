use super::*;

#[test]
fn truncate_str_does_not_split_multibyte_char_at_48000() {
    let chinese = "指";
    assert_eq!(chinese.len(), 3);
    let prefix = "a".repeat(47_999);
    let crafted =
        format!("{prefix}{chinese}更多中文内容unsubscribe https://example.com/unsubscribe");
    assert!(crafted.len() > 48_000);
    assert!(!crafted.is_char_boundary(48_000));
    let sliced = truncate_str(&crafted, 48_000);
    assert!(sliced.len() <= 48_000);
    assert!(crafted.is_char_boundary(sliced.len()));
    assert!(text_has_keyword(&crafted));
    let urls = extract_unsub_urls(&crafted);
    assert!(
        urls.iter().any(|u| u.contains("unsubscribe")),
        "urls={urls:?}"
    );
}

#[test]
fn truncate_str_short_and_exact_boundary() {
    assert_eq!(truncate_str("hello", 100), "hello");
    assert_eq!(truncate_str("hello", 5), "hello");
    assert_eq!(truncate_str("hello", 3), "hel");
    let s = "你好世界";
    let t = truncate_str(s, 5);
    assert!(s.is_char_boundary(t.len()));
    assert!(t.len() <= 5);
}

#[test]
fn extract_unsub_urls_prefers_unsubscribe_link() {
    let html = r#"正文 <a href="https://shop.example/unsub?x=1">退订</a> other https://a.com/page"#;
    let urls = extract_unsub_urls(html);
    assert!(urls.iter().any(|u| u.contains("unsub")), "urls={urls:?}");
}

#[test]
fn exclude_keywords_match_subject_and_domain() {
    let ex = normalize_exclude_keywords(&[
        "  OpenAI  ".to_owned(),
        String::new(),
        "openai".to_owned(), // 去重
        "内部".to_owned(),
    ]);
    assert_eq!(ex.len(), 2);
    assert!(text_matches_exclude("News from OpenAI team", &ex));
    assert!(text_matches_exclude("openai.com", &ex));
    assert!(text_matches_exclude("主题：内部通知", &ex));
    assert!(!text_matches_exclude("Weekly digest from shop", &ex));
}

#[test]
fn prefers_valid_list_header_without_a_keyword_in_subject() {
    let raw = b"Subject: News\r\nList-Unsubscribe: <https://news.example/remove?k=1>,\r\n <mailto:remove@news.example>\r\n\r\nBody";
    assert_eq!(
        header_unsubscribe_url(raw).as_deref(),
        Some("https://news.example/remove?k=1")
    );
    assert_eq!(
        unsubscribe_target_domain("https://display.example@actual.example/u"),
        None
    );
    assert_eq!(
        unsubscribe_target_domain("mailto:remove@news.example?subject=unsubscribe").as_deref(),
        Some("news.example")
    );
    assert!(
        extract_unsub_urls("unsubscribe unavailable; website https://news.example/").is_empty()
    );
}

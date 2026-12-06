//! 规则层表驱动测试（网络/上下文类）：IPv4/IPv6/URL/IM/证券账户。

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
fn ipv4() {
    for c in ["192.168.1.1", "10.0.0.254", "255.255.255.0"] {
        let hits = scan(&format!("网关 {c} 不通"), Kind::Ip);
        assert_eq!(hits.len(), 1, "{c}");
        assert_eq!(hits[0].text, c);
    }
    assert!(scan("256.300.1.1", Kind::Ip).is_empty());
    assert!(scan("1.2.3.4.5", Kind::Ip).is_empty());
}

#[test]
fn ipv6() {
    for c in ["::1", "fe80::1ff:fe23:4567:890a", "2001:db8::ff00:42:8329"] {
        let hits = scan(&format!("地址 {c} 绑定"), Kind::Ip);
        assert_eq!(hits.len(), 1, "{c}");
        assert_eq!(hits[0].text, c);
    }
    // 非 IPv6 的冒号串不报
    assert!(scan("时间 12:34:56", Kind::Ip).is_empty());
    assert!(scan("比例 1:2:3", Kind::Ip).is_empty());
}

#[test]
fn url() {
    // (text, expected_span, host_prefix)：host_end 应指向 host_prefix 之后。
    let cases: [(&str, &str, &str); 4] = [
        (
            "见 https://track.example.com/u/abc?id=9 谢谢",
            "https://track.example.com/u/abc?id=9",
            "https://track.example.com",
        ),
        (
            "入口 http://user:pw@h.io:8080/p 在此",
            "http://user:pw@h.io:8080/p",
            "http://user:pw@h.io:8080",
        ),
        (
            "内网 http://[2001:db8::1]:8443/a 文档",
            "http://[2001:db8::1]:8443/a",
            "http://[2001:db8::1]:8443",
        ),
        ("主页 https://a.io", "https://a.io", "https://a.io"),
    ];
    for (text, want, host_prefix) in cases {
        let hits = scan(text, Kind::Url);
        assert_eq!(hits.len(), 1, "{text}");
        let e = &hits[0];
        assert_eq!(e.text, want);
        let expect = e.start + u32::try_from(host_prefix.chars().count()).unwrap();
        assert_eq!(e.split, expect, "{text}");
    }
    // 裸域名不命中
    assert!(scan("访问 example.com 了解", Kind::Url).is_empty());
    assert!(scan("www.foo.bar/baz", Kind::Url).is_empty());
}

#[test]
fn im_account() {
    // spec 场景：`微信：abc_123` → span 只覆盖 abc_123
    let hits = scan("微信：abc_123", Kind::ImAccount);
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].text, "abc_123");
    assert_eq!(hits[0].start, 3);

    for (text, want) in [
        ("加我微信 quick_fox2024", "quick_fox2024"),
        ("QQ: 123456789", "123456789"),
        ("WeChat ID: zhang_san88", "zhang_san88"),
    ] {
        let hits = scan(text, Kind::ImAccount);
        assert_eq!(hits.len(), 1, "{text}");
        assert_eq!(hits[0].text, want);
    }
    // 孤立账号串不触发
    assert!(scan("用户名 abc_123 已占用", Kind::ImAccount).is_empty());
    assert!(scan("工号 1234567", Kind::ImAccount).is_empty());
}

#[test]
fn securities_account() {
    for (text, want) in [
        ("资金账户：A123456789", "A123456789"),
        ("证券账户 0123456789", "0123456789"),
        ("客户号: 99887766", "99887766"),
    ] {
        let hits = scan(text, Kind::SecuritiesAccount);
        assert_eq!(hits.len(), 1, "{text}");
        assert_eq!(hits[0].text, want);
    }
    assert!(scan("单号 99887766", Kind::SecuritiesAccount).is_empty());
    assert!(scan("资金 99887766 元", Kind::SecuritiesAccount).is_empty());
}

#[test]
fn no_overlap_in_output() {
    let text = "联系张三 13800138000，邮箱 a@b.co，网址 https://x.io/p，卡 6228480402526018153";
    let entities = detect_rules(text);
    let mut prev_end = 0u32;
    for e in &entities {
        assert!(e.start >= prev_end, "重叠输出: {entities:?}");
        prev_end = e.end;
    }
    assert!(!entities.is_empty());
}

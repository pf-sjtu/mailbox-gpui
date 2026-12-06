#[cfg(test)]
mod tests {
    use super::super::placeholder::{DeidSpan, apply_spans, normalize, render, restore};
    use std::collections::{HashMap, HashSet};

    #[test]
    fn normalize_rules_per_kind() {
        assert_eq!(normalize("EMAIL", "Alice@Example.COM"), "alice@example.com");
        assert_eq!(normalize("PHONE", "+86 138-0013-8000"), "13800138000");
        assert_eq!(normalize("PHONE", "138 0013 8000"), "13800138000");
        assert_eq!(normalize("URL", "https://a.com/p/"), "https://a.com/p");
        assert_eq!(normalize("PERSON", "张三"), "张三");
    }

    #[test]
    fn render_email_keeps_lowercase_domain() {
        // "wangwu.hr@corp.example.com" 中 '@' 的字符偏移为 9。
        assert_eq!(
            render("EMAIL", 2, "WangWu.HR@Corp.Example.COM", 9),
            "[[EMAIL_2]]@corp.example.com"
        );
        // split 缺失时回退按 @ 解析。
        assert_eq!(
            render("EMAIL", 2, "wangwu.hr@corp.example.com", 0),
            "[[EMAIL_2]]@corp.example.com"
        );
        // 原文无 @：只输出占位符。
        assert_eq!(render("EMAIL", 2, "not-an-email", 0), "[[EMAIL_2]]");
    }

    #[test]
    fn render_url_keeps_scheme_host() {
        // "https://pay.example.com" 共 23 字符。
        assert_eq!(
            render(
                "URL",
                5,
                "https://pay.example.com/invoice/8821?token=abc",
                23
            ),
            "https://pay.example.com/[[URL_5]]"
        );
        // 无路径同样输出 scheme://host/[[URL_n]]。
        assert_eq!(
            render("URL", 7, "http://h:8080", 13),
            "http://h:8080/[[URL_7]]"
        );
        // 含 userinfo 与端口（"https://user:pw@host:8080" 共 25 字符）。
        assert_eq!(
            render("URL", 9, "https://user:pw@host:8080/p", 25),
            "https://user:pw@host:8080/[[URL_9]]"
        );
        // split 缺失 → 整段占位符。
        assert_eq!(render("URL", 9, "https://h/p", 0), "[[URL_9]]");
        assert_eq!(render("PERSON", 3, "张三", 0), "[[PERSON_3]]");
    }

    #[test]
    fn apply_spans_sender_line() {
        let text = "王五 <wangwu.hr@corp.example.com>";
        // 字符偏移：王五 0..2；email 4..30；'@' 在 13。
        let spans = vec![
            DeidSpan {
                start: 0,
                end: 2,
                kind: "PERSON".to_owned(),
                split: 0,
            },
            DeidSpan {
                start: 4,
                end: 30,
                kind: "EMAIL".to_owned(),
                split: 13,
            },
        ];
        let mut counters: HashMap<String, u32> = HashMap::new();
        let outcome = apply_spans(text, &spans, |kind, _, _| {
            let counter = counters.entry(kind.to_owned()).or_insert(0);
            *counter += 1;
            *counter
        });
        assert_eq!(
            outcome.redacted,
            "[[PERSON_1]] <[[EMAIL_1]]@corp.example.com>"
        );
        assert_eq!(outcome.dropped, 0);
        assert_eq!(
            outcome.used,
            vec![("PERSON".to_owned(), 1), ("EMAIL".to_owned(), 1)]
        );
    }

    #[test]
    fn same_entity_reuses_ordinal_and_multibyte_offsets() {
        let text = "hi😀张三找了张三。";
        // 字符偏移：h0 i1 😀2 张3 三4 找5 了6 张7 三8 。9
        let spans = vec![
            DeidSpan {
                start: 3,
                end: 5,
                kind: "PERSON".to_owned(),
                split: 0,
            },
            DeidSpan {
                start: 7,
                end: 9,
                kind: "PERSON".to_owned(),
                split: 0,
            },
        ];
        let outcome = apply_spans(text, &spans, |_, _, _| 1);
        assert_eq!(outcome.redacted, "hi😀[[PERSON_1]]找了[[PERSON_1]]。");
        assert_eq!(outcome.used, vec![("PERSON".to_owned(), 1)]);
    }

    #[test]
    fn email_case_folds_to_same_placeholder() {
        // 同一实体的两种大小写形态映射到同一编号。
        let text = "Alice@Example.com 与 alice@example.com";
        // 'Alice@Example.com' 0..17；'alice@example.com' 20..37；'@' 分别在 5 与 25。
        let spans = vec![
            DeidSpan {
                start: 0,
                end: 17,
                kind: "EMAIL".to_owned(),
                split: 5,
            },
            DeidSpan {
                start: 20,
                end: 37,
                kind: "EMAIL".to_owned(),
                split: 25,
            },
        ];
        let outcome = apply_spans(text, &spans, |_, _, _| 7);
        assert_eq!(
            outcome.redacted,
            "[[EMAIL_7]]@example.com 与 [[EMAIL_7]]@example.com"
        );
        assert_eq!(outcome.used, vec![("EMAIL".to_owned(), 7)]);
    }

    #[test]
    fn overlapping_spans_keep_first_and_count_dropped() {
        let text = "abcdefghij";
        let spans = vec![
            DeidSpan {
                start: 0,
                end: 5,
                kind: "PERSON".to_owned(),
                split: 0,
            },
            DeidSpan {
                start: 3,
                end: 6,
                kind: "PHONE".to_owned(),
                split: 0,
            },
            DeidSpan {
                start: 7,
                end: 8,
                kind: "ORG".to_owned(),
                split: 0,
            },
        ];
        let outcome = apply_spans(text, &spans, |_, _, _| 1);
        assert_eq!(outcome.redacted, "[[PERSON_1]]fg[[ORG_1]]ij");
        assert_eq!(outcome.dropped, 1);
    }

    #[test]
    fn restore_tolerates_rewrite_and_keeps_hallucinations() {
        let allowed: HashSet<(String, u32)> = [
            ("PERSON".to_owned(), 3),
            ("URL".to_owned(), 2),
            ("EMAIL".to_owned(), 1),
        ]
        .into_iter()
        .collect();
        let lookup = |kind: &str, ordinal: u32| match (kind, ordinal) {
            ("PERSON", 3) => Some("张三".to_owned()),
            ("URL", 2) => Some("https://pay.example.com/invoice/8821?token=abc".to_owned()),
            ("EMAIL", 1) => Some("wangwu.hr@corp.example.com".to_owned()),
            _ => None,
        };
        assert_eq!(
            restore("回复 [[ person_3 ]]", &allowed, lookup),
            "回复 张三"
        );
        assert_eq!(
            restore("链接 https://pay.example.com/[[URL_2]]", &allowed, lookup),
            "链接 https://pay.example.com/invoice/8821?token=abc"
        );
        assert_eq!(
            restore("链接 [[URL_2]]", &allowed, lookup),
            "链接 https://pay.example.com/invoice/8821?token=abc"
        );
        assert_eq!(
            restore("[[email_1]]@Corp.Example.Com", &allowed, lookup),
            "wangwu.hr@corp.example.com"
        );
        assert_eq!(
            restore("[[EMAIL_1]]", &allowed, lookup),
            "wangwu.hr@corp.example.com"
        );
        // 幻觉占位符原样保留。
        assert_eq!(restore("[[PERSON_99]]", &allowed, lookup), "[[PERSON_99]]");
        assert_eq!(restore("[[ORG_1]]", &allowed, lookup), "[[ORG_1]]");
    }

    #[test]
    fn restore_preserves_literal_adjacent_text() {
        // 非 EMAIL/URL 占位符旁边的 scheme 前缀与 @domain 后缀是字面量。
        let allowed: HashSet<(String, u32)> = [("PERSON".to_owned(), 3), ("EMAIL".to_owned(), 1)]
            .into_iter()
            .collect();
        let lookup = |kind: &str, ordinal: u32| match (kind, ordinal) {
            ("PERSON", 3) => Some("张三".to_owned()),
            ("EMAIL", 1) => Some("a@b.com".to_owned()),
            _ => None,
        };
        assert_eq!(
            restore("[[PERSON_3]]@corp.example.com", &allowed, lookup),
            "张三@corp.example.com"
        );
        assert_eq!(
            restore("见 ftp://f/[[PERSON_3]]", &allowed, lookup),
            "见 ftp://f/张三"
        );
        // 渲染域名后紧跟的字面量（句点等）必须归还。
        assert_eq!(
            restore("联系 [[EMAIL_1]]@b.com.", &allowed, lookup),
            "联系 a@b.com."
        );
    }

    // ---------- 伪随机往返属性测试 ----------

    struct XorShift(u64);

    impl XorShift {
        fn next(&mut self) -> u64 {
            let mut x = self.0;
            x ^= x >> 12;
            x ^= x << 25;
            x ^= x >> 27;
            self.0 = x;
            x.wrapping_mul(0x2545_F491_4F6C_DD1D)
        }

        /// 取 `[0, n)` 的随机下标。
        fn below(&mut self, n: usize) -> usize {
            let n = u64::try_from(n).expect("n fits u64");
            usize::try_from(self.next() % n).expect("mod result < n")
        }
    }

    const ALPHABET: &[char] = &[
        'a', 'b', 'c', 'x', 'y', 'z', 'A', 'B', '0', '1', '8', '9', ' ', '@', '.', '/', '-', ':',
        '_', '+', '。', '，', '张', '三', '李', '王', '五', '😀', '🎉', '<', '>', '?', '!', 's',
        'h', 't', 'p',
    ];

    const KINDS: &[&str] = &["PERSON", "PHONE", "EMAIL", "URL", "ORG", "OTHER"];

    /// 随机 span 的 split：EMAIL 取首个 '@' 字符偏移，URL 取 authority 结束偏移，否则 0。
    fn split_for(kind: &str, original: &str) -> u32 {
        let chars: Vec<char> = original.chars().collect();
        match kind {
            "EMAIL" => chars.iter().position(|ch| *ch == '@').map_or(0, |index| {
                u32::try_from(index).expect("char index fits u32")
            }),
            "URL" => original.find("://").map_or(0, |scheme_end| {
                let byte_authority = scheme_end + 3;
                let rest = &original[byte_authority..];
                let authority_bytes = rest.find('/').unwrap_or(rest.len());
                u32::try_from(original[..byte_authority + authority_bytes].chars().count())
                    .expect("char index fits u32")
            }),
            _ => 0,
        }
    }

    #[test]
    fn apply_restore_roundtrip_random() {
        let mut rng = XorShift(0x9E37_79B9_7F4A_7C15);
        for round in 0..50 {
            let char_count = 1 + rng.below(120);
            let text: String = (0..char_count)
                .map(|_| ALPHABET[rng.below(ALPHABET.len())])
                .collect();

            // 生成随机非重叠 span：打乱下标取 2k 个排序成对。
            let span_count = rng.below(6);
            let mut positions: Vec<usize> = (0..=char_count).collect();
            for index in 0..positions.len() {
                let swap = index + rng.below(positions.len() - index);
                positions.swap(index, swap);
            }
            let mut cuts: Vec<usize> = positions[..2 * span_count].to_vec();
            cuts.sort_unstable();
            let mut spans = Vec::new();
            for pair in cuts.chunks(2) {
                if pair[0] == pair[1] {
                    continue;
                }
                let kind = KINDS[rng.below(KINDS.len())];
                let original: String = text.chars().skip(pair[0]).take(pair[1] - pair[0]).collect();
                spans.push(DeidSpan {
                    start: pair[0],
                    end: pair[1],
                    kind: kind.to_owned(),
                    split: split_for(kind, &original),
                });
            }

            // 实体字典：(kind, normalized) → ordinal；(kind, ordinal) → original。
            let mut dict: HashMap<(String, String), u32> = HashMap::new();
            let mut lookup: HashMap<(String, u32), String> = HashMap::new();
            let mut counters: HashMap<String, u32> = HashMap::new();
            let outcome = apply_spans(&text, &spans, |kind, normalized, original| {
                let key = (kind.to_owned(), normalized.to_owned());
                if let Some(ordinal) = dict.get(&key) {
                    return *ordinal;
                }
                let counter = counters.entry(kind.to_owned()).or_insert(0);
                *counter += 1;
                dict.insert(key, *counter);
                lookup.insert((kind.to_owned(), *counter), original.to_owned());
                *counter
            });
            let allowed: HashSet<(String, u32)> = outcome.used.iter().cloned().collect();
            let restored = restore(&outcome.redacted, &allowed, |kind, ordinal| {
                lookup.get(&(kind.to_owned(), ordinal)).cloned()
            });
            assert_eq!(
                restored, text,
                "round {round} roundtrip failed: redacted={:?} spans={spans:?}",
                outcome.redacted
            );
        }
    }
}

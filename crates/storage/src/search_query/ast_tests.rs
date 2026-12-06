use super::*;

struct Generator(u64);

impl Generator {
    fn next(&mut self, upper: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        usize::try_from(self.0 % upper as u64).expect("余数小于 usize 上限")
    }

    fn value(&mut self) -> String {
        const PARTS: &[&str] = &[
            "",
            "\"",
            "\\",
            ":",
            " ",
            "\t",
            "　",
            "中文",
            "OR",
            "-",
            "*",
            "NEAR",
            "from:a",
            "2024-02-29",
            "7d",
        ];
        (0..self.next(7))
            .map(|_| PARTS[self.next(PARTS.len())])
            .collect()
    }

    fn word(&mut self) -> SearchWord {
        if self.next(2) == 0 {
            SearchWord::Term(self.value())
        } else {
            SearchWord::Phrase(self.value())
        }
    }

    fn token(&mut self) -> SearchToken {
        match self.next(10) {
            0 => SearchToken::Word(self.word()),
            1 => SearchToken::Exclude(self.word()),
            2 => SearchToken::Or {
                left: self.word(),
                right: self.word(),
                more: (0..self.next(4)).map(|_| self.word()).collect(),
            },
            3 => SearchToken::OrJoin,
            4 => SearchToken::Field {
                name: [
                    SearchField::From,
                    SearchField::To,
                    SearchField::Subject,
                    SearchField::Filename,
                ][self.next(4)],
                value: self.value(),
                negated: self.next(2) == 0,
            },
            5 => SearchToken::Flag(
                [
                    SearchFlag::Attachment,
                    SearchFlag::Unread,
                    SearchFlag::Starred,
                ][self.next(3)],
                self.next(2) == 0,
            ),
            6 => SearchToken::DateBound(
                [
                    SearchDate::After,
                    SearchDate::Before,
                    SearchDate::NewerThan,
                    SearchDate::OlderThan,
                ][self.next(4)],
                self.value(),
            ),
            7 => SearchToken::Scope(
                [SearchScope::In, SearchScope::Account][self.next(2)],
                (0..self.next(4)).map(|_| self.value()).collect(),
            ),
            8 => SearchToken::Unknown {
                raw: UnknownSearch::Condition {
                    key: [
                        "custom", "-Other", "IS", "from", "in", "one:two", "un known", "",
                    ][self.next(8)]
                    .into(),
                    value: self.value(),
                },
            },
            _ => SearchToken::Unknown {
                raw: UnknownSearch::UnclosedQuote(self.value()),
            },
        }
    }
}

#[test]
fn round9_seeded_ast_serialization_is_invertible() {
    let mut generator = Generator(0x53e9_4558_96cb_f10d);
    for case in 0..4096 {
        let ast = SearchAst {
            tokens: (0..=generator.next(16))
                .map(|_| generator.token())
                .collect(),
        };
        let text = ast.serialize();
        let parsed = SearchAst::parse(&text);
        assert_eq!(parsed, ast, "case {case}: {text:?}");
        assert_eq!(parsed.to_query(2_000_000_000), ast.to_query(2_000_000_000));
    }
}

#[test]
fn round9_completion_keeps_diagnostic_and_visible_conditions() {
    let text = r#"subject:"broken is:unread from:"Alice Smith" tail" ha"#;
    let expected =
        SearchAst::parse(r#"subject:"broken is:unread from:"Alice Smith" tail" has:attachment"#);
    let actual = SearchAst::complete(text, "has:attachment");
    assert_eq!(actual, expected);
    assert_eq!(SearchAst::parse(&actual.serialize()), expected);
}

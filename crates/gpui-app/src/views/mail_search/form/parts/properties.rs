use super::Parts;
use mailbox_service::{
    SearchAst, SearchDate, SearchField, SearchFlag, SearchScope, SearchToken, quote_if_needed,
};

const TERMS: &[&str] = &[
    "alpha",
    "OR",
    "-",
    "*",
    "NEAR",
    "12:30",
    "中文",
    r#""主题: 正文""#,
    r#""""#,
    r#""  ""#,
    "-draft",
    r#"-"old ""draft""""#,
    r"-C:\草稿",
    "is:read",
    "is:unread",
    "is:flagged",
    "has:no-attachment",
    "bad:field",
    "after:bad",
    "after:",
    "older_than:2w",
    "newer_than:7d",
    "before:2024-01-01",
    "subject:report",
    r#"from:" A B ""#,
    r#"in:"""Sales"" ""Ops"""#,
    r#"in:"已发送 邮件""#,
    r#"in:"C:\\文件夹""#,
    r#"account:"""研发"" ""北区"""#,
    r#"account:"Work Account""#,
    "account:personal",
    r#"subject:"unclosed"#,
    r#"12:"30"#,
    r#"tail""#,
    r#"subject:"C:\\报告 ""Q1""""#,
    "from:",
    r#"account:"""#,
];
const VALUES: &[&str] = &[
    "",
    "\"",
    r"\",
    ":",
    " ",
    "  中文  ",
    "OR",
    "-",
    "*",
    "NEAR",
    r#""Sales" "Ops""#,
    r#"编辑 "报告" C:\附件"#,
    "12:30",
    "Sent Items",
];

struct Generator(u64);

impl Generator {
    fn next(&mut self, upper: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        usize::try_from(self.0 % upper as u64).expect("余数小于 usize 上限")
    }

    fn sample(&mut self, values: &[&'static str]) -> &'static str {
        values[self.next(values.len())]
    }

    fn draft(&mut self) -> String {
        (0..=self.next(18))
            .map(|_| {
                if self.next(3) == 0 {
                    let value: String = (0..self.next(5)).map(|_| self.sample(VALUES)).collect();
                    let quoted = quote_if_needed(&value, true);
                    let key =
                        self.sample(&["", "-", "from:", "subject:", "in:", "account:", "unknown:"]);
                    format!("{key}{quoted}")
                } else {
                    self.sample(TERMS).to_owned()
                }
            })
            .collect::<Vec<_>>()
            .join(" ")
    }
}

#[derive(Clone, Copy, Debug)]
enum Control {
    Field(usize, SearchField),
    Unread,
    Scope(usize, SearchScope),
    Date(usize, bool),
}

impl Control {
    const ALL: [Self; 7] = [
        Self::Field(0, SearchField::From),
        Self::Field(2, SearchField::Subject),
        Self::Unread,
        Self::Scope(8, SearchScope::Account),
        Self::Scope(9, SearchScope::In),
        Self::Date(6, false),
        Self::Date(7, true),
    ];

    fn owns(self, token: &SearchToken) -> bool {
        if token.diagnostic().is_some() {
            return false;
        }
        match (self, token) {
            (
                Self::Field(_, field),
                SearchToken::Field {
                    name,
                    negated: false,
                    ..
                },
            ) => field == *name,
            (Self::Unread, SearchToken::Flag(SearchFlag::Unread, _)) => true,
            (Self::Scope(_, scope), SearchToken::Scope(name, _)) => scope == *name,
            (Self::Date(_, before), SearchToken::DateBound(date, _)) => date.is_before() == before,
            _ => false,
        }
    }

    fn edit(self, form: &mut Parts, random: &mut Generator) -> (bool, Vec<SearchToken>) {
        match self {
            Self::Field(index, name) => {
                let value = random.sample(VALUES);
                let changed = replace_field(form, index, value.into());
                let replacement = (!value.is_empty()).then(|| SearchToken::Field {
                    name,
                    value: value.into(),
                    negated: false,
                });
                (changed, replacement.into_iter().collect())
            }
            Self::Unread => {
                let choice = (form.statuses[1] + 1 + random.next(2)) % 3;
                form.statuses[1] = choice;
                let replacement =
                    (choice != 0).then_some(SearchToken::Flag(SearchFlag::Unread, choice == 1));
                (true, replacement.into_iter().collect())
            }
            Self::Scope(index, scope) => {
                let names: Vec<_> = (0..random.next(4)).map(|_| random.sample(VALUES)).collect();
                let display = names
                    .iter()
                    .map(|name| quote_if_needed(name, true))
                    .collect::<Vec<_>>()
                    .join(" ");
                let changed = replace_field(form, index, display);
                let replacement = names
                    .into_iter()
                    .map(|name| SearchToken::Scope(scope, vec![name.into()]))
                    .collect();
                (changed, replacement)
            }
            Self::Date(index, before) => {
                let value = random.sample(&["", "2024-02-29", "7d", "2w", "bad", r#"坏 "日期""#]);
                let changed = replace_field(form, index, value.into());
                let replacement = (!value.is_empty()).then(|| {
                    SearchToken::DateBound(SearchDate::for_value(before, value), value.into())
                });
                (changed, replacement.into_iter().collect())
            }
        }
    }
}

fn replace_field(form: &mut Parts, index: usize, value: String) -> bool {
    let changed = form.fields[index] != value;
    form.fields[index] = value;
    changed
}

#[test]
fn round9_seeded_form_edits_preserve_untouched_ast_nodes() {
    let mut random = Generator(0xf6af_d9b3_38ae_e586);
    for case in 0..4096 {
        let mut draft = random.draft();
        let control = Control::ALL[random.next(Control::ALL.len())];
        if matches!(control, Control::Scope(..)) {
            draft.push_str(r#" in:Inbox in:"Sent Items" account:personal account:"Work Account""#);
        }
        let original = SearchAst::parse(&draft);
        let mut form = Parts::from_query(&draft);
        assert_eq!(form.ast(), original, "{draft:?}");
        let (changed, replacement) = control.edit(&mut form, &mut random);
        let mut expected = Vec::new();
        let mut replacement = Some(replacement);
        for token in original.tokens {
            if changed && control.owns(&token) {
                expected.extend(replacement.take().into_iter().flatten());
            } else {
                expected.push(token);
            }
        }
        if changed {
            expected.extend(replacement.into_iter().flatten());
        }
        let edited = form.ast();
        let text = edited.serialize();
        assert_eq!(
            edited.tokens, expected,
            "case {case}, edit {control:?}: {draft:?} → {text:?}"
        );
        assert_eq!(
            SearchAst::parse(&text),
            edited,
            "case {case}: {draft:?} → {text:?}"
        );
    }
}

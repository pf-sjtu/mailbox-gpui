use super::*;
use std::collections::HashSet;

pub(crate) struct TokenCollector {
    tokens: Vec<String>,
    seen: HashSet<String>,
}

impl TokenCollector {
    pub(crate) fn new() -> Self {
        Self {
            tokens: Vec::new(),
            seen: HashSet::new(),
        }
    }

    pub(crate) fn push(&mut self, token: String) {
        if !token.is_empty() && !self.seen.contains(&token) {
            self.seen.insert(token.clone());
            self.tokens.push(token);
        }
    }

    pub(crate) fn into_joined(self) -> String {
        self.tokens.join(" ")
    }

    pub(crate) fn into_vec(self) -> Vec<String> {
        self.tokens
    }
}

pub(crate) fn contains_like_pattern(value: &str) -> String {
    let mut pattern = String::from("%");
    for character in value.trim().chars() {
        if matches!(character, '%' | '_' | '\\') {
            pattern.push('\\');
        }
        pattern.push(character);
    }
    pattern.push('%');
    pattern
}

pub(crate) fn tokenize_search_query(text: &str) -> String {
    let mut tokens = TokenCollector::new();
    for raw_segment in text.split_whitespace() {
        let segment = raw_segment.trim();
        if let Some(prefix) = ascii_prefix_term(segment) {
            tokens.push(prefix);
        } else {
            extend_search_tokens(segment, &mut tokens);
        }
    }
    tokens.into_joined()
}

pub(crate) fn highlight_terms(query: &str) -> Vec<String> {
    let mut terms = TokenCollector::new();
    for raw_segment in query.split_whitespace() {
        let segment = raw_segment.trim();
        let term = segment.strip_suffix('*').unwrap_or(segment).trim();
        if !term.is_empty() {
            terms.push(term.to_owned());
        }
    }
    terms.into_vec()
}

pub(crate) fn highlight_text(text: &str, terms: &[String]) -> Vec<SearchHighlightSpan> {
    if text.is_empty() {
        return Vec::new();
    }
    let mut ranges = Vec::new();
    for term in terms {
        ranges.extend(find_highlight_ranges(text, term));
    }
    if ranges.is_empty() {
        return vec![SearchHighlightSpan {
            text: text.to_owned(),
            highlighted: false,
        }];
    }
    ranges.sort_unstable_by_key(|range| range.0);
    let ranges = merge_ranges(ranges);
    let mut spans = Vec::new();
    let mut cursor = 0;
    for (start, end) in ranges {
        if start > cursor {
            spans.push(SearchHighlightSpan {
                text: text[cursor..start].to_owned(),
                highlighted: false,
            });
        }
        spans.push(SearchHighlightSpan {
            text: text[start..end].to_owned(),
            highlighted: true,
        });
        cursor = end;
    }
    if cursor < text.len() {
        spans.push(SearchHighlightSpan {
            text: text[cursor..].to_owned(),
            highlighted: false,
        });
    }
    spans
}

pub(crate) fn find_highlight_ranges(text: &str, term: &str) -> Vec<(usize, usize)> {
    if term
        .chars()
        .all(|character| character.is_ascii_alphanumeric())
    {
        find_ascii_case_insensitive_ranges(text, term)
    } else {
        find_exact_ranges(text, term)
    }
}

pub(crate) fn find_ascii_case_insensitive_ranges(text: &str, term: &str) -> Vec<(usize, usize)> {
    let lower_text = text.to_ascii_lowercase();
    let lower_term = term.to_ascii_lowercase();
    find_ranges_in_haystack(&lower_text, &lower_term)
}

pub(crate) fn find_exact_ranges(text: &str, term: &str) -> Vec<(usize, usize)> {
    find_ranges_in_haystack(text, term)
}

pub(crate) fn find_ranges_in_haystack(haystack: &str, needle: &str) -> Vec<(usize, usize)> {
    if needle.is_empty() {
        return Vec::new();
    }
    let mut ranges = Vec::new();
    let mut offset = 0;
    while let Some(position) = haystack[offset..].find(needle) {
        let start = offset + position;
        let end = start + needle.len();
        ranges.push((start, end));
        offset = end;
    }
    ranges
}

pub(crate) fn merge_ranges(ranges: Vec<(usize, usize)>) -> Vec<(usize, usize)> {
    let mut merged: Vec<(usize, usize)> = Vec::new();
    for (start, end) in ranges {
        if let Some((_, previous_end)) = merged.last_mut()
            && start <= *previous_end
        {
            *previous_end = (*previous_end).max(end);
            continue;
        }
        merged.push((start, end));
    }
    merged
}

pub(crate) fn tokenize_search_text(text: &str) -> String {
    let mut terms = tokenize_search_terms(text);
    append_search_positions(&mut terms, text);
    terms
}

pub(crate) fn tokenize_search_terms(text: &str) -> String {
    let mut tokens = TokenCollector::new();
    extend_search_tokens(text, &mut tokens);
    tokens.into_joined()
}

// unicode61 索引私用区字符。普通词的归一化不产生这些前缀。
const POSITION_WORD: char = '\u{e000}';
const POSITION_PUNCT: char = '\u{e001}';
const POSITION_SEPARATOR: char = '\u{e002}';
const POSITION_BOUNDARY: char = '\u{e003}';
const VALUE_SEPARATOR: char = '\x1e';

/// 将收件人或附件名编码为多值搜索字段，保留各元素的短语边界。
#[must_use]
pub fn join_search_values<S: AsRef<str>>(values: impl IntoIterator<Item = S>) -> String {
    let mut joined = String::new();
    for value in values {
        let value = value.as_ref().trim();
        if value.is_empty() {
            continue;
        }
        if !joined.is_empty() {
            joined.push(VALUE_SEPARATOR);
        }
        // 字段原文中的控制字符仅作为元素内空白。
        if value.contains(VALUE_SEPARATOR) {
            joined.push_str(&value.replace(VALUE_SEPARATOR, " "));
        } else {
            joined.push_str(value);
        }
    }
    joined
}

pub(crate) fn tokenize_search_list(text: &str) -> String {
    let mut terms = TokenCollector::new();
    for value in text.split(VALUE_SEPARATOR) {
        extend_search_tokens(value, &mut terms);
    }
    let mut indexed = terms.into_joined();
    replace_search_list_positions(&mut indexed, Some(text));
    indexed
}

pub(crate) fn has_search_list_positions(indexed: &str) -> bool {
    indexed.contains(POSITION_BOUNDARY)
}

pub(crate) fn replace_search_list_positions(indexed: &mut String, raw: Option<&str>) {
    strip_search_positions(indexed);
    let mut values = raw
        .into_iter()
        .flat_map(|raw| raw.split(VALUE_SEPARATOR))
        .map(tokenize_search_positions)
        .filter(|positions| !positions.is_empty());
    if let Some(first) = values.next() {
        indexed.extend([' ', POSITION_SEPARATOR, ' ', POSITION_BOUNDARY, ' ']);
        indexed.push_str(&first);
        for positions in values {
            indexed.extend([' ', POSITION_BOUNDARY, ' ']);
            indexed.push_str(&positions);
        }
    }
}

pub(crate) fn has_search_positions(indexed: &str) -> bool {
    indexed.contains(POSITION_SEPARATOR)
}

pub(crate) fn append_search_positions(indexed: &mut String, raw: &str) {
    let positions = tokenize_search_positions(raw);
    if !positions.is_empty() {
        indexed.push(' ');
        indexed.push(POSITION_SEPARATOR);
        indexed.push(' ');
        indexed.push_str(&positions);
    }
}

pub(crate) fn replace_search_positions(indexed: &mut String, raw: &str) {
    strip_search_positions(indexed);
    append_search_positions(indexed, raw);
}

fn strip_search_positions(indexed: &mut String) {
    if let Some(start) = indexed.find(POSITION_SEPARATOR) {
        // 分隔符前保留一个由编码器插入的 ASCII 空格。
        indexed.truncate(start - 1);
    }
}

/// 连续词项使用真实顺序。汉字逐字入位，避免 Jieba 分词依上下文改变短语边界。
pub(crate) fn tokenize_search_positions(text: &str) -> String {
    use std::fmt::Write as _;
    let mut positions = String::new();
    let mut in_word = false;
    for ch in text.chars() {
        if ch.is_alphanumeric() && !is_cjk_unified(ch) {
            if !in_word {
                positions.push(' ');
                positions.push(POSITION_WORD);
                in_word = true;
            }
            positions.push(ch);
        } else {
            in_word = false;
            if is_cjk_unified(ch) {
                let _ = write!(positions, " {POSITION_WORD}{ch}");
            } else if !ch.is_whitespace() && !ch.is_control() {
                let _ = write!(positions, " {POSITION_PUNCT}{:x}", u32::from(ch));
            }
        }
    }
    positions.trim_start().to_owned()
}

pub(crate) fn is_literal_search_term(term: &str) -> bool {
    // 残缺查询保留的尾部引号仍按普通词归一化。
    term.contains([':', '\\'])
        || term.starts_with('-')
        || term.eq_ignore_ascii_case("OR")
        || term.contains(char::is_whitespace)
}

pub(crate) fn cached_tokenize_search_text(
    cache: &mut HashMap<String, String>,
    text: &str,
) -> String {
    if let Some(tokenized) = cache.get(text) {
        return tokenized.clone();
    }
    let tokenized = tokenize_search_text(text);
    cache.insert(text.to_owned(), tokenized.clone());
    tokenized
}

pub(crate) fn extend_search_tokens(text: &str, tokens: &mut TokenCollector) {
    for word in search_jieba().cut_for_search(text, true) {
        push_normalized_segments(word.word, tokens);
    }
    push_chinese_ngrams(text, tokens);
}

pub(crate) fn search_jieba() -> &'static Jieba {
    SEARCH_JIEBA.get_or_init(Jieba::new)
}

pub(crate) fn ascii_prefix_term(segment: &str) -> Option<String> {
    let stem = segment.strip_suffix('*')?;
    (!stem.is_empty()
        && stem
            .chars()
            .all(|character| character.is_ascii_alphanumeric()))
    .then(|| format!("{}*", stem.to_ascii_lowercase()))
}

pub(crate) fn push_normalized_segments(text: &str, tokens: &mut TokenCollector) {
    let mut ascii = String::new();
    let mut chinese = String::new();
    for character in text.chars() {
        if character.is_ascii_alphanumeric() {
            flush_token(&mut chinese, tokens);
            ascii.push(character.to_ascii_lowercase());
        } else if is_cjk_unified(character) {
            flush_token(&mut ascii, tokens);
            chinese.push(character);
        } else {
            flush_token(&mut ascii, tokens);
            flush_token(&mut chinese, tokens);
        }
    }
    flush_token(&mut ascii, tokens);
    flush_token(&mut chinese, tokens);
}

pub(crate) fn push_chinese_ngrams(text: &str, tokens: &mut TokenCollector) {
    let mut run = Vec::new();
    for character in text.chars() {
        if is_cjk_unified(character) {
            run.push(character);
        } else {
            push_run_ngrams(&run, tokens);
            run.clear();
        }
    }
    push_run_ngrams(&run, tokens);
}

pub(crate) fn push_run_ngrams(run: &[char], tokens: &mut TokenCollector) {
    for width in 1..=run.len().min(4) {
        for window in run.windows(width) {
            tokens.push(window.iter().collect());
        }
    }
}

pub(crate) fn flush_token(buffer: &mut String, tokens: &mut TokenCollector) {
    if !buffer.is_empty() {
        tokens.push(std::mem::take(buffer));
    }
}

pub(crate) fn is_cjk_unified(character: char) -> bool {
    ('\u{4E00}'..='\u{9FFF}').contains(&character)
}

/// 归一化附件的落盘文件名：只保留安全字符，并挡住路径穿越与 Windows 保留名。
///
/// 保留名（`CON`、`NUL`、`COM1` 等）经这里加前缀后不会再被系统解释为设备；
/// 全是点的名字（`.`、`..`）改写为下划线，避免 `put_attachment` 写到父目录。
pub(crate) fn sanitize_filename(filename: &str) -> String {
    // 先剥掉 Windows 会静默丢弃的结尾点/空格，再逐字符归一化。
    let trimmed = filename.trim_end_matches(['.', ' ']);
    let cleaned: String = trimmed
        .chars()
        .map(|ch| match ch {
            'a'..='z' | 'A'..='Z' | '0'..='9' | '.' | '-' | '_' => ch,
            _ => '_',
        })
        .collect();
    if cleaned.is_empty() {
        return "_".to_owned();
    }
    let stem = cleaned.split('.').next().unwrap_or(cleaned.as_str());
    if RESERVED_WINDOWS_NAMES
        .iter()
        .any(|name| stem.eq_ignore_ascii_case(name))
    {
        return format!("_{cleaned}");
    }
    cleaned
}

/// Windows 会把这些名字当作设备而非普通文件，落盘前必须改写。
const RESERVED_WINDOWS_NAMES: [&str; 22] = [
    "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8",
    "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitize_filename_blocks_traversal_and_windows_reserved_names() {
        assert_eq!(sanitize_filename(".."), "_");
        assert_eq!(sanitize_filename("."), "_");
        // 分隔符被替换，名字不含路径分隔符也就不可能穿越；前导点保留无安全影响。
        assert_eq!(sanitize_filename("../etc/passwd"), ".._etc_passwd");
        assert_eq!(sanitize_filename("CON.txt"), "_CON.txt");
        assert_eq!(sanitize_filename("nul"), "_nul");
        assert_eq!(sanitize_filename("report.pdf"), "report.pdf");
        assert_eq!(sanitize_filename("trailing.  "), "trailing");
        assert_eq!(sanitize_filename(""), "_");
    }

    #[test]
    fn tokenize_deduplicates_in_first_seen_order_and_handles_64k_body() {
        let out = tokenize_search_terms("Alpha beta alpha 中文词组 中文");
        let parts: Vec<&str> = out.split_whitespace().collect();
        assert_eq!(parts.iter().filter(|&&t| t == "alpha").count(), 1);
        assert_eq!(parts.iter().filter(|&&t| t == "中文").count(), 1);
        assert!(parts.iter().position(|&t| t == "alpha") < parts.iter().position(|&t| t == "beta"));

        let mut big = String::with_capacity(64 * 1024);
        for i in 0..2000 {
            use std::fmt::Write;
            let _ = writeln!(big, "第{i}条发票金额确认 token{i} Alpha");
        }
        let tokenized = tokenize_search_text(&big);
        assert!(tokenized.contains("token1999"));
        assert!(tokenized.contains("发票"));
    }
}

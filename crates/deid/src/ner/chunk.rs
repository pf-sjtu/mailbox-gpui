//! 长文本切片：按换行/句末标点切段，贪心装入 ≤桶长−2 的 token 窗口，
//! 相邻片段保留 token 重叠，供跨边界实体合并。
//!
//! token 计数通过 `Fn(&str) -> usize` 注入：生产用真实 tokenizer，
//! 测试可注入 `chars().count()` 等假实现。

use crate::types::char_to_byte_offset;

/// 默认三桶长度（含 CLS/SEP 占位时可用容量为桶长−2）。
pub const DEFAULT_BUCKETS: [usize; 3] = [128, 256, 512];
/// 相邻片段默认重叠 token 数。
pub const DEFAULT_OVERLAP: usize = 32;

/// 切片配置。
#[derive(Debug, Clone)]
pub struct ChunkConfig {
    /// 可选桶长，升序。
    pub buckets: [usize; 3],
    /// 相邻片段重叠 token 数。
    pub overlap_tokens: usize,
}

impl Default for ChunkConfig {
    fn default() -> Self {
        Self {
            buckets: DEFAULT_BUCKETS,
            overlap_tokens: DEFAULT_OVERLAP,
        }
    }
}

impl ChunkConfig {
    /// 由任意桶集合构造切片配置。
    ///
    /// 桶集合经 [`normalize_buckets`] 补齐成固定 3 槽位（切片算法按
    /// `buckets[2]` 取最大容量），因此单桶部署（只加载 `model_128.onnx`）
    /// 传 `&[128]` 即可。
    #[must_use]
    pub fn with_buckets(buckets: &[usize]) -> Self {
        Self {
            buckets: normalize_buckets(buckets),
            overlap_tokens: DEFAULT_OVERLAP,
        }
    }
}

/// 真实桶集合：去零、去重、升序、最多 3 个；空集合回退默认三桶。
///
/// 这是**要建推理会话的桶**——每多一个桶就多一份完整权重与一份 QNN 图
/// （本机实测每桶约 +1.0GB 常驻）。**不要**用 [`normalize_buckets`] 的补齐
/// 结果去建会话：单桶补齐成 `[b,b,b]` 会退化成三个同桶会话，内存白吃三份。
#[must_use]
pub fn resolve_buckets(buckets: &[usize]) -> Vec<usize> {
    let mut v: Vec<usize> = buckets.iter().copied().filter(|b| *b > 0).collect();
    v.sort_unstable();
    v.dedup();
    if v.is_empty() {
        return DEFAULT_BUCKETS.to_vec();
    }
    v.truncate(3);
    v
}

/// 切片用桶槽位：先 [`resolve_buckets`]，不足 3 个用末值补齐。
///
/// 仅供 [`ChunkConfig`] 内部使用；建会话请用 [`resolve_buckets`]。
#[must_use]
pub fn normalize_buckets(buckets: &[usize]) -> [usize; 3] {
    let v = resolve_buckets(buckets);
    let last = v[v.len() - 1];
    [v[0], v[(1).min(v.len() - 1)], last]
}

/// 一个待推理片段（char 偏移、左闭右开，均已回映到原文坐标系）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Chunk {
    /// 起始 char 偏移（含重叠前缀）。
    pub start: usize,
    /// 结束 char 偏移。
    pub end: usize,
    /// 本片段实际推理区起点：片段自己的正文从 `body_start` 开始，
    /// `[start, body_start)` 是上一片段的重叠上下文。
    pub body_start: usize,
    /// 选定的桶长（≥ token 数 + 2 的最小桶）。
    pub bucket: usize,
    /// token 数（不含特殊符号）。
    pub tokens: usize,
}

/// 句末切分符：换行与句末标点（标点归入前一句）。
fn is_sentence_break(c: char) -> bool {
    matches!(c, '\n' | '。' | '！' | '？' | '!' | '?' | '；' | ';')
}

/// 把文本切成句段（保留分隔符在段尾），返回 char 偏移区间。
/// 纯分隔符段（如孤立 `\n`）并入后一句，不产生空段。
fn sentences(text: &str) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut start = 0usize;
    let mut has_content = false; // 当前段是否含非分隔符字符
    for (i, c) in text.chars().enumerate() {
        if is_sentence_break(c) {
            if has_content {
                out.push((start, i + 1));
                start = i + 1;
                has_content = false;
            }
            // 否则该分隔符并入当前（未闭合）段
        } else {
            has_content = true;
        }
    }
    if start < text.chars().count() {
        out.push((start, text.chars().count()));
    }
    out
}

/// 在 `text[..end_char]` 尾部向前回溯，找到覆盖至多 `budget` 个 token
/// 的最大起点（char 偏移）。二分查找，counter 调用 O(log n)。
fn backtrack_tokens(
    text: &str,
    end_char: usize,
    budget: usize,
    count: &dyn Fn(&str) -> usize,
) -> usize {
    let mut lo = 0usize;
    let mut hi = end_char;
    // 不变式：[lo, end) 的 token 数可能超 budget，[hi, end) 一定不超。
    while lo < hi {
        let mid = lo.midpoint(hi);
        let byte_mid = char_to_byte_offset(text, mid);
        let byte_end = char_to_byte_offset(text, end_char);
        if count(&text[byte_mid..byte_end]) <= budget {
            hi = mid;
        } else {
            lo = mid + 1;
        }
    }
    lo
}

/// 返回容纳 `tokens + 2`（CLS/SEP）的最小桶；超出最大桶时返回最大桶。
fn pick_bucket(buckets: &[usize; 3], tokens: usize) -> usize {
    buckets
        .iter()
        .copied()
        .find(|b| tokens + 2 <= *b)
        .unwrap_or(buckets[2])
}

/// 主切片入口。
#[must_use]
pub fn chunk_text(text: &str, cfg: &ChunkConfig, count: &dyn Fn(&str) -> usize) -> Vec<Chunk> {
    let max_cap = cfg.buckets[2].saturating_sub(2);
    if max_cap == 0 || text.is_empty() {
        return Vec::new();
    }

    // 1) 句段 → 超上限的段按 token 预算二分切成小节。
    let mut pieces: Vec<(usize, usize, usize)> = Vec::new(); // (start_char, end_char, tokens)
    for (s, e) in sentences(text) {
        let seg = &text[char_to_byte_offset(text, s)..char_to_byte_offset(text, e)];
        let tokens = count(seg);
        if tokens <= max_cap {
            pieces.push((s, e, tokens));
            continue;
        }
        // 超大句段：按字符二分逐个切出 ≤max_cap token 的片。
        let mut cur = s;
        while cur < e {
            let rest_tokens =
                count(&text[char_to_byte_offset(text, cur)..char_to_byte_offset(text, e)]);
            if rest_tokens <= max_cap {
                pieces.push((cur, e, rest_tokens));
                break;
            }
            // 找最大 mid 使 [cur, mid) 的 token ≤ max_cap。
            let mut lo = cur + 1;
            let mut hi = e;
            while lo < hi {
                let mid = (lo + hi).div_ceil(2);
                let piece = &text[char_to_byte_offset(text, cur)..char_to_byte_offset(text, mid)];
                if count(piece) <= max_cap {
                    lo = mid;
                } else {
                    hi = mid - 1;
                }
            }
            let piece_tokens =
                count(&text[char_to_byte_offset(text, cur)..char_to_byte_offset(text, lo)]);
            pieces.push((cur, lo, piece_tokens));
            cur = lo;
        }
    }

    // 2) 贪心装桶：当前 chunk 装不下就开新 chunk。
    let mut chunks: Vec<Chunk> = Vec::new();
    let mut cur_start = 0usize;
    let mut cur_end = 0usize;
    let mut cur_tokens = 0usize;
    let flush = |chunks: &mut Vec<Chunk>, start, end, tokens| {
        chunks.push(Chunk {
            start,
            end,
            body_start: start,
            bucket: pick_bucket(&cfg.buckets, tokens),
            tokens,
        });
    };
    for (s, e, tokens) in pieces {
        if cur_tokens > 0 && cur_tokens + tokens > max_cap {
            flush(&mut chunks, cur_start, cur_end, cur_tokens);
            cur_tokens = 0;
        }
        if cur_tokens == 0 {
            cur_start = s;
        }
        cur_end = e;
        cur_tokens += tokens;
    }
    if cur_tokens > 0 {
        flush(&mut chunks, cur_start, cur_end, cur_tokens);
    }

    // 3) 相邻片段回溯重叠：重叠计入本片段 token 预算，不能超桶长−2。
    for chunk in chunks.iter_mut().skip(1) {
        let body = chunk.start;
        let room = chunk.bucket.saturating_sub(2).saturating_sub(chunk.tokens);
        let budget = cfg.overlap_tokens.min(room);
        let overlap_start = backtrack_tokens(text, body, budget, count).min(body);
        chunk.start = overlap_start;
        chunk.body_start = body;
    }
    chunks
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::char_slice;

    /// 测试用计数器：1 char = 1 token（中文友好的粗近似）。
    fn char_count(s: &str) -> usize {
        s.chars().count()
    }

    #[test]
    fn short_text_single_chunk() {
        let cfg = ChunkConfig::default();
        let chunks = chunk_text("请联系张三。", &cfg, &char_count);
        assert_eq!(chunks.len(), 1);
        assert_eq!(chunks[0].bucket, 128);
        assert_eq!((chunks[0].start, chunks[0].end), (0, 6));
    }

    #[test]
    fn sentence_boundaries_respected() {
        let text = "第一句。第二句！\n第三句";
        let cfg = ChunkConfig::default();
        let chunks = chunk_text(text, &cfg, &char_count);
        assert_eq!(chunks.len(), 1); // 全部装进 128 桶
        let segs = sentences(text);
        assert_eq!(segs.len(), 3);
        assert_eq!(char_slice(text, segs[0].0, segs[0].1), "第一句。");
    }

    #[test]
    fn long_text_splits_with_overlap() {
        // 3000 个汉字、每 50 字一句 → 必超 512 桶，产生多片段与重叠。
        let mut text = String::new();
        for i in 0..60 {
            text.push_str(&"字".repeat(49));
            text.push('。');
            let _ = i;
        }
        assert_eq!(text.chars().count(), 3000);
        let cfg = ChunkConfig::default();
        let chunks = chunk_text(&text, &cfg, &char_count);
        assert!(chunks.len() >= 6, "3000 tokens / 510 cap → ≥6 chunks");
        for (i, c) in chunks.iter().enumerate() {
            assert!(c.tokens <= 510);
            if i > 0 {
                assert!(c.start < c.body_start, "chunk {i} 应有重叠前缀");
                assert!(c.body_start - c.start <= 32);
            }
        }
        // 片段体区间无缝覆盖全文。
        assert_eq!(chunks[0].body_start, 0);
        for i in 1..chunks.len() {
            assert_eq!(chunks[i].body_start, chunks[i - 1].end);
        }
        assert_eq!(chunks.last().unwrap().end, 3000);
    }

    #[test]
    fn oversized_single_sentence_hard_splits() {
        let text = "汉".repeat(1200);
        let cfg = ChunkConfig::default();
        let chunks = chunk_text(&text, &cfg, &char_count);
        assert!(chunks.len() >= 3);
        assert!(chunks.iter().all(|c| c.tokens <= 510));
    }

    #[test]
    fn empty_text_no_chunks() {
        assert!(chunk_text("", &ChunkConfig::default(), &char_count).is_empty());
    }

    #[test]
    fn normalize_buckets_rules() {
        assert_eq!(normalize_buckets(&[]), DEFAULT_BUCKETS);
        assert_eq!(normalize_buckets(&[128]), [128, 128, 128]);
        assert_eq!(normalize_buckets(&[512]), [512, 512, 512]);
        assert_eq!(normalize_buckets(&[256, 128]), [128, 256, 256]);
        assert_eq!(normalize_buckets(&[128, 128, 0]), [128, 128, 128]);
        assert_eq!(normalize_buckets(&[64, 128, 256, 512]), [64, 128, 256]);
    }

    #[test]
    fn resolve_buckets_keeps_only_real_sessions() {
        // 建会话只看真实桶：单桶不能被补齐成三份权重/三张 QNN 图。
        assert_eq!(resolve_buckets(&[128]), vec![128]);
        assert_eq!(resolve_buckets(&[512]), vec![512]);
        assert_eq!(resolve_buckets(&[128, 128]), vec![128]);
        assert_eq!(resolve_buckets(&[256, 128]), vec![128, 256]);
        assert_eq!(resolve_buckets(&[256, 128, 512]), vec![128, 256, 512]);
        assert_eq!(resolve_buckets(&[64, 128, 256, 512]), vec![64, 128, 256]);
        assert_eq!(resolve_buckets(&[0, 0]), DEFAULT_BUCKETS.to_vec());
        assert_eq!(resolve_buckets(&[]), DEFAULT_BUCKETS.to_vec());
        // 切片槽位与真实桶必须配套：单桶 session + 单桶切片上限。
        assert_eq!(
            ChunkConfig::with_buckets(&resolve_buckets(&[128])).buckets,
            [128, 128, 128]
        );
    }

    #[test]
    fn single_bucket_slices_long_text_with_overlap() {
        // 单 128 桶：可用容量 126，每片最多 126 token，重叠 32。
        let mut text = String::new();
        for _ in 0..40 {
            text.push_str(&"字".repeat(49));
            text.push('。');
        }
        let cfg = ChunkConfig::with_buckets(&[128]);
        assert_eq!(cfg.buckets, [128, 128, 128]);
        let chunks = chunk_text(&text, &cfg, &char_count);
        assert!(!chunks.is_empty());
        assert!(chunks.iter().all(|c| c.bucket == 128));
        assert!(chunks.iter().all(|c| c.tokens <= 126));
        // 每片除首片外都带重叠前缀，且不越出上一片正文。
        for (i, c) in chunks.iter().enumerate() {
            if i > 0 {
                assert!(c.start < c.body_start, "chunk {i} 应有重叠前缀");
                assert!(c.body_start - c.start <= 32);
            }
        }
        assert_eq!(chunks[0].body_start, 0);
        for i in 1..chunks.len() {
            assert_eq!(chunks[i].body_start, chunks[i - 1].end);
        }
        assert_eq!(chunks.last().unwrap().end, text.chars().count());
    }
}

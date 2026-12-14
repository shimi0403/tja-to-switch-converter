//! Metadata rules ported from `UnityFsHelper.cs` (`IsExcluded`,
//! `ResolveGenreNo`, `StripTags`) and `tja_to_switch.ps1`
//! (`Strip-RichTextTags`, `Normalize-SongTitle`).
//!
//! The brief pins single-argument forms. Reading of those signatures:
//! - [`genre_no`] evaluates one candidate string through the per-candidate
//!   steps of `ResolveGenreNo` (folderPath, tjaGenre, folder). The
//!   multi-candidate caller loop belongs to the Task 4 pipeline.
//! - [`is_excluded`] takes the already-derived directory part (the
//!   source-relative directory of `IsExcluded`, or its parent/grandparent
//!   fallback) plus the TJA genre string.
//!
//! Caller-loop trap for genre resolution (`ResolveGenreNo`,
//! `UnityFsHelper.cs:1046-1074`): the source iterates candidates
//! `[parentFolderName, tjaGenre, folderName]` and per candidate does
//! whitespace → `continue` (skip), excluded-token → `return -1`
//! immediately (later candidates are NOT tried), match → `return code`.
//! The pinned [`genre_no`] collapses excluded-stop and no-match to the
//! same `-1` for a single candidate, so a caller loop of "first
//! `genre_no >= 0` wins" is wrong: `["08 pop", "J-POP"]` resolves to
//! `-1` in the source but to `0` under the naive loop. Callers must
//! apply [`is_excluded_candidate`] per candidate, in order, and stop
//! on `true`.

use unicode_normalization::UnicodeNormalization;

/// Song ID: `tja` + lower-case 8-digit hex of the bridge `file_hash`.
/// Pinned: 305441741 (0x1234abcd) -> "tja1234abcd".
pub fn song_id(file_hash: u32) -> String {
    format!("tja{file_hash:08x}")
}

/// 32-bit MurmurHash2 matching `TekaTeka._3rdParty.MurmurHash2.Hash(byte[])`
/// (m = 0x5bd1e995, r = 24, seed = 0xc58f1a7a; empty slice returns 0).
pub fn murmur_hash2(data: &[u8]) -> u32 {
    const M: u32 = 0x5bd1_e995;
    const R: u32 = 24;
    const SEED: u32 = 0xc58f_1a7a;

    if data.is_empty() {
        return 0;
    }
    let mut h = SEED ^ (data.len() as u32);
    let (chunks, rem) = data.as_chunks::<4>();
    for &chunk in chunks {
        let mut k = u32::from_le_bytes(chunk);
        k = k.wrapping_mul(M);
        k ^= k >> R;
        k = k.wrapping_mul(M);
        h = h.wrapping_mul(M);
        h ^= k;
    }
    if rem.len() == 3 {
        h ^= (rem[2] as u32) << 16;
    }
    if rem.len() >= 2 {
        h ^= (rem[1] as u32) << 8;
    }
    if !rem.is_empty() {
        h ^= rem[0] as u32;
        h = h.wrapping_mul(M);
    }
    h ^= h >> 13;
    h = h.wrapping_mul(M);
    h ^= h >> 15;
    h
}

const TAG_NAMES: [&str; 9] = [
    "font", "color", "size", "b", "i", "u", "s", "mark", "mspace",
];

/// If a rich-text tag starts at byte `lt` (which must be `<`), return the
/// byte index just past its closing `>`. Mirrors
/// `</?(?:font|color|size|b|i|u|s|mark|mspace)(?:=[^>]*)?>`:
/// the tag name must be followed directly by `>` or `=` ... `>`.
fn tag_end(text: &str, lt: usize) -> Option<usize> {
    let after_lt = &text[lt + 1..];
    let after_lt = after_lt.strip_prefix('/').unwrap_or(after_lt);
    for name in TAG_NAMES {
        // `get` (not slicing): name.len() may fall mid-char when `<` is
        // followed by non-ASCII text, which is simply not a tag. Once
        // `head` ASCII-matches `name`, slicing at name.len() is safe.
        if let Some(head) = after_lt.get(..name.len()) {
            if !head.eq_ignore_ascii_case(name) {
                continue;
            }
            let rest = &after_lt[name.len()..];
            if let Some(stripped) = rest.strip_prefix('>') {
                return Some(text.len() - stripped.len());
            }
            if rest.starts_with('=') {
                if let Some(gt) = rest.find('>') {
                    return Some(lt + 1 + (after_lt.len() - rest.len()) + gt + 1);
                }
            }
        }
    }
    None
}

/// `StripTags` / `Strip-RichTextTags`: remove rich-text tags, then trim.
pub fn strip_rich_tags(text: &str) -> String {
    if text.is_empty() {
        return String::new();
    }
    let mut out = String::with_capacity(text.len());
    let mut cursor = 0usize;
    let bytes = text.as_bytes();
    while cursor < bytes.len() {
        match bytes[cursor..].iter().position(|&b| b == b'<') {
            Some(off) => {
                let lt = cursor + off;
                match tag_end(text, lt) {
                    Some(end) => {
                        out.push_str(&text[cursor..lt]);
                        cursor = end;
                    }
                    None => {
                        out.push_str(&text[cursor..=lt]);
                        cursor = lt + 1;
                    }
                }
            }
            None => {
                out.push_str(&text[cursor..]);
                break;
            }
        }
    }
    out.trim().to_string()
}

/// `Normalize-SongTitle` (tja_to_switch.ps1:130-134): strip tags, NFKC,
/// lower-case, remove all whitespace.
pub fn normalize_title(text: &str) -> String {
    let clean = strip_rich_tags(text);
    if clean.is_empty() {
        return String::new();
    }
    clean
        .nfkc()
        .collect::<String>()
        .to_lowercase()
        .chars()
        .filter(|c| !c.is_whitespace())
        .collect()
}

/// ExcludedRegex without the `^08`/`^10` anchors
/// (UnityFsHelper.cs:1005), matched against an already lower-cased string:
/// `(taiko\s*tower|live\s*festival|道場|段位|dan-?i|dojo|tower)`.
fn contains_excluded(lower: &str) -> bool {
    if lower.contains("道場")
        || lower.contains("段位")
        || lower.contains("dojo")
        || lower.contains("tower")
    {
        return true;
    }
    contains_dani(lower)
        || contains_ws_join(lower, "taiko", "tower")
        || contains_ws_join(lower, "live", "festival")
}

fn contains_dani(lower: &str) -> bool {
    let mut rest = lower;
    while let Some(pos) = rest.find("dan") {
        let after = &rest[pos + 3..];
        let after = after.strip_prefix('-').unwrap_or(after);
        if after.starts_with('i') {
            return true;
        }
        rest = &rest[pos + 3..];
    }
    false
}

/// True if `first` occurs, followed by zero or more whitespace chars,
/// followed by `second` (the `\s*` in the source regexes).
fn contains_ws_join(lower: &str, first: &str, second: &str) -> bool {
    let mut rest = lower;
    while let Some(pos) = rest.find(first) {
        let after = &rest[pos + first.len()..];
        let skipped: usize = after
            .char_indices()
            .take_while(|(_, c)| c.is_whitespace())
            .map(|(i, c)| i + c.len_utf8())
            .last()
            .unwrap_or(0);
        if after[skipped..].starts_with(second) {
            return true;
        }
        rest = &rest[pos + first.len()..];
    }
    false
}

fn starts_with_word_boundary_code(raw: &str, code: &str) -> bool {
    // `^08\b` / `^10\b`: code at start, then a word boundary.
    match raw.strip_prefix(code) {
        None => false,
        Some("") => true,
        Some(rest) => {
            let c = rest.chars().next().unwrap();
            !(c.is_ascii_alphanumeric() || c == '_')
        }
    }
}

/// Excluded-token predicate of `ResolveGenreNo`
/// (`ExcludedGenreTokenRegex`, `UnityFsHelper.cs:1006`, applied at
/// line 1056): `(taiko\s*tower|live\s*festival|道場|段位|dan-?i|dojo|tower|^08\b|^10\b)`,
/// case-insensitive. In the source loop a candidate matching this
/// returns `-1` immediately without trying later candidates — see the
/// module-level caller-loop trap note. Whitespace-only candidates
/// match nothing here; the source still skips them explicitly
/// (`continue`) before this check.
pub fn is_excluded_candidate(candidate: &str) -> bool {
    contains_excluded(&candidate.to_lowercase())
        || starts_with_word_boundary_code(candidate, "08")
        || starts_with_word_boundary_code(candidate, "10")
}

/// `IsExcluded` reduced to its two tested strings: the directory part
/// derived from the TJA path, and the TJA genre. Whitespace-only genre
/// is skipped, as in the source.
///
/// Note this uses `ExcludedRegex` (`UnityFsHelper.cs:1005`), which —
/// unlike the genre token regex — has no `^08\b`/`^10\b` anchors. It
/// answers the exclusion gate only; genre resolution additionally
/// needs [`is_excluded_candidate`] per candidate.
pub fn is_excluded(dir_part: &str, tja_genre: &str) -> bool {
    if contains_excluded(&dir_part.to_lowercase()) {
        return true;
    }
    if !tja_genre.trim().is_empty() && contains_excluded(&tja_genre.to_lowercase()) {
        return true;
    }
    false
}

/// One candidate through `ResolveGenreNo`'s steps
/// (UnityFsHelper.cs:1043-1075). Returns -1 for excluded tokens and for
/// no match.
///
/// Trap: for a single candidate this collapses the source's two
/// distinct `-1` outcomes — excluded-token (stop the whole resolution)
/// and no-match (try the next candidate). Multi-candidate callers must
/// follow the source loop (see module docs): skip whitespace
/// candidates, stop with `-1` on [`is_excluded_candidate`], otherwise
/// take the first `genre_no >= 0`.
pub fn genre_no(candidate: &str) -> i32 {
    if candidate.trim().is_empty() {
        return -1;
    }
    if is_excluded_candidate(candidate) {
        return -1;
    }

    // Clean: strip leading digits plus following [\.\s_-]*, trim, lower.
    let mut clean_start = 0usize;
    {
        let bytes = candidate.as_bytes();
        let mut i = 0;
        while i < bytes.len() && bytes[i].is_ascii_digit() {
            i += 1;
        }
        if i > 0 {
            clean_start = i;
            for c in candidate[i..].chars() {
                if c == '.' || c == '_' || c == '-' || c.is_whitespace() {
                    clean_start += c.len_utf8();
                } else {
                    break;
                }
            }
        }
    }
    let clean = candidate[clean_start..].trim().to_lowercase();

    if matches!(
        clean.as_str(),
        "pop" | "pops" | "jpop" | "j-pop" | "ポップス"
    ) {
        return 0;
    }
    if matches!(clean.as_str(), "anime" | "アニメ") {
        return 1;
    }
    if matches!(clean.as_str(), "vocaloid" | "ボーカロイド" | "ボカロ") {
        return 2;
    }
    if [
        "children",
        "kids",
        "folk",
        "variety",
        "touhou",
        "バラエティ",
        "どうよう",
        "キッズ",
        "東方",
    ]
    .iter()
    .any(|p| clean.starts_with(p))
        || starts_with_ws_join(&clean, "children", "and", "folk")
    {
        return 3;
    }
    if clean.starts_with("classic")
        || clean.starts_with("classical")
        || clean.starts_with("クラシック")
    {
        return 5;
    }
    if clean.starts_with("game") || clean.starts_with("ゲーム") {
        return 6;
    }
    if clean.starts_with("namco") || clean.starts_with("ナムコ") {
        return 7;
    }

    // Numeric folder codes on the trimmed raw candidate: ^01(\s|$), etc.
    let trimmed = candidate.trim();
    for (code, no) in [("01", 0), ("02", 1), ("03", 2), ("04", 3), ("09", 7)] {
        if let Some(rest) = trimmed.strip_prefix(code) {
            if rest.is_empty() || rest.starts_with(|c: char| c.is_whitespace()) {
                return no;
            }
        }
    }
    -1
}

/// `children\s+and\s+folk` prefix: word, 1+ whitespace, word, 1+ whitespace,
/// word. (The plain `children` prefix above already covers it; kept so the
/// port mirrors every alternation branch.)
fn starts_with_ws_join(s: &str, first: &str, second: &str, third: &str) -> bool {
    let Some(rest) = s.strip_prefix(first) else {
        return false;
    };
    let rest = skip_ws(rest, true);
    let Some(rest) = rest.and_then(|r| r.strip_prefix(second)) else {
        return false;
    };
    skip_ws(rest, true).is_some_and(|r| r.starts_with(third))
}

fn skip_ws(s: &str, require_one: bool) -> Option<&str> {
    let skipped: usize = s
        .char_indices()
        .take_while(|(_, c)| c.is_whitespace())
        .map(|(i, c)| i + c.len_utf8())
        .last()
        .unwrap_or(0);
    if require_one && skipped == 0 {
        return None;
    }
    Some(&s[skipped..])
}

#[cfg(test)]
mod tests {
    use super::{genre_no, is_excluded_candidate, murmur_hash2, song_id, strip_rich_tags};

    #[test]
    fn murmur_hash2_pinned_vectors() {
        let vectors = [
            (&b""[..], 0x0000_0000u32),
            (b"a", 0x4c6f_6723),
            (b"ab", 0x2f6c_1130),
            (b"abc", 0x2a57_c006),
            (b"abcd", 0x329f_594a),
            (b"abcde", 0xfcdb_5494),
            (b"hello world", 0xfa15_23c6),
        ];
        for (input, expected) in vectors {
            assert_eq!(murmur_hash2(input), expected, "mismatch for {input:?}");
        }
        assert_eq!(song_id(murmur_hash2(b"hello world")), "tjafa1523c6");
    }

    #[test]
    fn strip_tags_cases() {
        assert_eq!(strip_rich_tags("<font=#fff>Hi</font>"), "Hi");
        // Faithful quirk: the source regex requires `=` directly after the
        // tag name, so `<font color=...>` (space) is not stripped.
        assert_eq!(
            strip_rich_tags("<font color=\"#fff\">Hi</font>"),
            "<font color=\"#fff\">Hi"
        );
        assert_eq!(strip_rich_tags("<B>bold</B>"), "bold");
        assert_eq!(strip_rich_tags("a<mspace>b"), "ab");
        // Not tags: name not directly followed by > or =...>.
        assert_eq!(strip_rich_tags("<fonts>"), "<fonts>");
        assert_eq!(strip_rich_tags("<font >"), "<font >");
        assert_eq!(strip_rich_tags("plain"), "plain");
        assert_eq!(strip_rich_tags("  trimmed  "), "trimmed");
        // `<` followed by non-ASCII text: not a tag, and no panic
        // (fix round 1, Critical 2).
        assert_eq!(strip_rich_tags("<あ>"), "<あ>");
        assert_eq!(strip_rich_tags("<π>hello"), "<π>hello");
        assert_eq!(strip_rich_tags("題<あいことば>です"), "題<あいことば>です");
    }

    /// The `ResolveGenreNo` caller loop (UnityFsHelper.cs:1053-1074)
    /// built from the pinned single-candidate API.
    fn resolve_like_csharp(candidates: &[&str]) -> i32 {
        for raw in candidates {
            if raw.trim().is_empty() {
                continue; // whitespace candidate: skip
            }
            if is_excluded_candidate(raw) {
                return -1; // excluded token: stop, do not try later candidates
            }
            let no = genre_no(raw);
            if no >= 0 {
                return no;
            }
        }
        -1
    }

    #[test]
    fn excluded_candidate_token_predicate() {
        assert!(is_excluded_candidate("08 pop"));
        assert!(is_excluded_candidate("08"));
        assert!(is_excluded_candidate("10 something"));
        assert!(is_excluded_candidate("道場"));
        assert!(is_excluded_candidate("Taiko Tower"));
        // `^08\b` needs a word boundary: "08pop" is not an excluded token.
        assert!(!is_excluded_candidate("08pop"));
        assert!(!is_excluded_candidate("01 pop"));
        assert!(!is_excluded_candidate("J-POP"));
        assert!(!is_excluded_candidate(""));
        assert!(!is_excluded_candidate("   "));
    }

    #[test]
    fn genre_caller_loop_excluded_stop_and_whitespace_skip() {
        // Source: -1 (excluded token stops). Naive "first >= 0" loop: 0.
        assert_eq!(resolve_like_csharp(&["08 pop", "J-POP"]), -1);
        // Whitespace candidate is skipped, next candidate resolves.
        assert_eq!(resolve_like_csharp(&["  ", "J-POP"]), 0);
        // No-match candidate falls through to the next candidate.
        assert_eq!(resolve_like_csharp(&["unknown", "アニメ"]), 1);
        assert_eq!(resolve_like_csharp(&["", "   "]), -1);
    }
}

//! TJA quick title scan, port of `ReadQuickTitles`
//! (`UnityFsHelper.cs:1542-1607`).
//!
//! Per file: read only the first 4096 bytes; decode UTF-8 BOM, else
//! strict UTF-8, else Shift-JIS; scan at most 45 lines, stopping at
//! `#START` or `COURSE:`; pick TITLEJA/TITLE/TITLEEN by preference with
//! the source fallback order; strip rich-text tags. Missing or
//! unreadable files and empty results are skipped silently, as in the
//! source (per-file exceptions are swallowed there).

use std::collections::HashMap;
use std::fs::File;
use std::io::Read;
use std::path::PathBuf;

use crate::metadata::strip_rich_tags;

const MAX_BYTES: usize = 4096;
const MAX_LINES: usize = 45;

pub fn quick_titles(paths: &[PathBuf], prefer_english: bool) -> HashMap<PathBuf, String> {
    let mut result = HashMap::new();
    for path in paths {
        if let Some(title) = read_quick_title(path, prefer_english) {
            result.insert(path.clone(), title);
        }
    }
    result
}

fn read_quick_title(path: &PathBuf, prefer_english: bool) -> Option<String> {
    let mut buf = Vec::new();
    let mut file = File::open(path).ok()?;
    file.by_ref()
        .take(MAX_BYTES as u64)
        .read_to_end(&mut buf)
        .ok()?;
    if buf.is_empty() {
        return None;
    }

    let text: String = if buf.starts_with(&[0xEF, 0xBB, 0xBF]) {
        // .NET Encoding.UTF8 (replacement fallback) on the post-BOM bytes.
        String::from_utf8_lossy(&buf[3..]).into_owned()
    } else {
        match std::str::from_utf8(&buf) {
            Ok(s) => s.to_string(),
            Err(_) => encoding_rs::SHIFT_JIS.decode(&buf).0.into_owned(),
        }
    };

    let (mut title, mut title_ja, mut title_en): (Option<String>, Option<String>, Option<String>) =
        (None, None, None);
    for line in split_lines(&text).into_iter().take(MAX_LINES) {
        let t = line.trim();
        if starts_with_ci(t, "#START") || starts_with_ci(t, "COURSE:") {
            break;
        }
        if starts_with_ci(t, "TITLEJA:") {
            title_ja = Some(t[8..].trim().to_string());
        } else if starts_with_ci(t, "TITLE:") {
            title = Some(t[6..].trim().to_string());
        } else if starts_with_ci(t, "TITLEEN:") {
            title_en = Some(t[8..].trim().to_string());
        }
    }

    fn non_empty(o: &Option<String>) -> Option<&str> {
        o.as_deref().filter(|s| !s.is_empty())
    }
    let chosen = if prefer_english {
        non_empty(&title_en)
            .or_else(|| non_empty(&title))
            .or_else(|| non_empty(&title_ja))
    } else {
        non_empty(&title_ja)
            .or_else(|| non_empty(&title))
            .or_else(|| non_empty(&title_en))
    };
    let chosen = strip_rich_tags(chosen.unwrap_or(""));
    if chosen.is_empty() {
        None
    } else {
        Some(chosen)
    }
}

fn starts_with_ci(s: &str, prefix: &str) -> bool {
    // `get` (not slicing): prefix.len() may fall mid-char on non-ASCII
    // lines (e.g. Japanese `//` comments), which must simply not match.
    s.get(..prefix.len())
        .is_some_and(|p| p.eq_ignore_ascii_case(prefix))
}

/// Split like .NET `StringReader.ReadLine`: terminators `\r\n`, `\n`, `\r`.
fn split_lines(text: &str) -> Vec<&str> {
    let mut lines = Vec::new();
    let mut start = 0usize;
    let bytes = text.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        match bytes[i] {
            b'\n' => {
                lines.push(&text[start..i]);
                i += 1;
                start = i;
            }
            b'\r' => {
                lines.push(&text[start..i]);
                i += 1;
                if i < bytes.len() && bytes[i] == b'\n' {
                    i += 1;
                }
                start = i;
            }
            _ => i += 1,
        }
    }
    if start < text.len() {
        lines.push(&text[start..]);
    }
    lines
}

//! Rule tests ported from `UnityFsHelper.cs` / `tja_to_switch.ps1`.
//!
//! Two literals in the Task 3 brief Step 1 contradict the source of truth
//! and are asserted with the source values instead (see task-3-report.md):
//! - `genre_no("J-POP")`: brief says 1, `UnityFsHelper.cs:1059` returns 0
//!   for `(pop|pops|j-?pop|ポップス)` (1 is anime, line 1060).
//! - `normalize_title("Ａ Ｂ")`: brief says `"a b"`, `tja_to_switch.ps1:133`
//!   removes all whitespace (`-replace '\s+', ''`), giving `"ab"`.

use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;

use converter_core::metadata::{genre_no, is_excluded, normalize_title, song_id};
use converter_core::slots::{allocate_with_initial_used, SlotError};
use converter_core::tja::quick_titles;

/// Empty-start-slot pack, via the production entry point.
fn allocate(sizes: &[u64], cap_mb: u64, start: u32) -> Result<Vec<u32>, SlotError> {
    allocate_with_initial_used(sizes, cap_mb, start, &[])
}

#[test]
fn genre_no_jpop_is_zero_per_csharp() {
    // UnityFsHelper.cs:1059 `^(pop|pops|j-?pop|ポップス)$` -> 0.
    assert_eq!(genre_no("J-POP"), 0);
    assert_eq!(genre_no("jpop"), 0);
    assert_eq!(genre_no("ポップス"), 0);
}

#[test]
fn genre_no_other_mappings_and_unknown() {
    assert_eq!(genre_no("unknown"), -1);
    assert_eq!(genre_no(""), -1);
    // UnityFsHelper.cs:1060-1065, 1068-1072.
    assert_eq!(genre_no("アニメ"), 1);
    assert_eq!(genre_no("vocaloid"), 2);
    assert_eq!(genre_no("バラエティ"), 3);
    assert_eq!(genre_no("クラシック"), 5);
    assert_eq!(genre_no("ゲーム"), 6);
    assert_eq!(genre_no("ナムコオリジナル"), 7);
    assert_eq!(genre_no("02 アニメ"), 1); // numeric prefix stripped, then matched
    assert_eq!(genre_no("01 unknown-genre"), 0); // ^01(\s|$) numeric code
    assert_eq!(genre_no("09 unknown-genre"), 7);
    // Excluded genre tokens short-circuit to -1 (UnityFsHelper.cs:1056).
    assert_eq!(genre_no("08"), -1);
    assert_eq!(genre_no("10 something"), -1);
    assert_eq!(genre_no("道場"), -1);
}

#[test]
fn is_excluded_matches_dir_and_genre() {
    assert!(is_excluded("dojo/foo", "道場"));
    assert!(!is_excluded("pop/foo", "J-POP"));
    // ExcludedRegex (UnityFsHelper.cs:1005) on genre alone.
    assert!(is_excluded("pop/foo", "Taiko Tower"));
    assert!(is_excluded("pop/foo", "段位道場"));
    assert!(!is_excluded("pop/foo", ""));
    assert!(!is_excluded("pop/foo", "   "));
}

#[test]
fn normalize_title_removes_whitespace_per_ps1() {
    // tja_to_switch.ps1:130-134: strip tags, NFKC, lower, remove \s+.
    assert_eq!(normalize_title("Ａ Ｂ"), "ab");
    assert_eq!(normalize_title("<font=#ffffff>Ａ</font> Ｂ"), "ab");
    assert_eq!(normalize_title("  Hello\tWorld  "), "helloworld");
    // Empty after tag strip stays empty (no panic).
    assert_eq!(normalize_title("<b></b>"), "");
    assert_eq!(normalize_title(""), "");
}

#[test]
fn song_id_format_pin() {
    // Bridge README pin: 305441741 (0x1234abcd) -> tja1234abcd.
    assert_eq!(song_id(305_441_741), "tja1234abcd");
    assert_eq!(song_id(0), "tja00000000");
    assert_eq!(song_id(u32::MAX), "tjaffffffff");
}

fn temp_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "converter-core-rules-{}-{}",
        std::process::id(),
        tag
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

#[test]
fn quick_titles_prefer_english_and_fallbacks() {
    let dir = temp_dir("quick");
    let a = dir.join("a.tja");
    fs::write(
        &a,
        "TITLEJA:日本語タイトル\nTITLE:Default Title\nTITLEEN:English Title\n",
    )
    .unwrap();
    // No TITLEEN and no TITLE: prefer-english falls back to TITLEJA.
    let b = dir.join("b.tja");
    fs::write(&b, "TITLEJA:日本語のみ\n").unwrap();
    // Tags stripped from the chosen title.
    let c = dir.join("c.tja");
    fs::write(&c, "TITLEEN:<font>Tagged</font>\nTITLEJA:タグ付き\n").unwrap();

    let en: HashMap<PathBuf, String> = quick_titles(&[a.clone(), b.clone(), c.clone()], true);
    assert_eq!(en.get(&a).map(String::as_str), Some("English Title"));
    assert_eq!(en.get(&b).map(String::as_str), Some("日本語のみ"));
    assert_eq!(en.get(&c).map(String::as_str), Some("Tagged"));

    let ja = quick_titles(&[a.clone(), b.clone(), c], false);
    assert_eq!(ja.get(&a).map(String::as_str), Some("日本語タイトル"));
    assert_eq!(ja.get(&b).map(String::as_str), Some("日本語のみ"));

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn quick_titles_decoding_and_limits() {
    let dir = temp_dir("quick2");
    // UTF-8 BOM + text.
    let bom = dir.join("bom.tja");
    let mut bytes = vec![0xEF, 0xBB, 0xBF];
    bytes.extend_from_slice("TITLEJA:BOMタイトル\n".as_bytes());
    fs::write(&bom, bytes).unwrap();

    // Shift-JIS (not valid UTF-8): "TITLEJA:テスト曲" in SJIS.
    let sjis = dir.join("sjis.tja");
    let mut bytes: Vec<u8> = vec![
        0x54, 0x49, 0x54, 0x4C, 0x45, 0x4A, 0x41, 0x3A, 0x83, 0x65, 0x83, 0x58, 0x83, 0x67, 0x8B,
        0xC8,
    ];
    bytes.extend_from_slice(b"\nTITLE:Default\n");
    fs::write(&sjis, bytes).unwrap();

    // TITLE after #START is ignored; title before #START wins.
    let start = dir.join("start.tja");
    fs::write(&start, "TITLEJA:前に\n#START\nTITLEJA:後に\n").unwrap();

    // TITLEJA beyond the 45-line limit is not seen -> no entry.
    let late = dir.join("late.tja");
    let mut content = String::from("WAVE:foo.ogg\n");
    for _ in 0..50 {
        content.push_str("COMMENT:fill\n");
    }
    content.push_str("TITLEJA:遅い\n");
    fs::write(&late, content).unwrap();

    // Missing file is skipped silently (ReadQuickTitles catches per-file).
    let missing = dir.join("missing.tja");

    let titles = quick_titles(
        &[bom.clone(), sjis.clone(), start.clone(), late, missing],
        false,
    );
    assert_eq!(titles.get(&bom).map(String::as_str), Some("BOMタイトル"));
    assert_eq!(titles.get(&sjis).map(String::as_str), Some("テスト曲"));
    assert_eq!(titles.get(&start).map(String::as_str), Some("前に"));

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn quick_titles_japanese_comment_line_does_not_panic() {
    // Regression (fix round 1, Critical 1): a `//` comment line with
    // Japanese text before the TITLE lines must not panic prefix checks.
    let dir = temp_dir("quick-nonascii-comment");
    let path = dir.join("comment.tja");
    fs::write(
        &path,
        "// コメントです\nTITLEJA:タイトル曲\nTITLEEN:Title\n",
    )
    .unwrap();

    let ja = quick_titles(std::slice::from_ref(&path), false);
    assert_eq!(ja.get(&path).map(String::as_str), Some("タイトル曲"));
    let en = quick_titles(std::slice::from_ref(&path), true);
    assert_eq!(en.get(&path).map(String::as_str), Some("Title"));

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn normalize_title_non_ascii_after_lt_does_not_panic() {
    // Regression (fix round 1, Critical 2): `<` followed by non-ASCII
    // text is not a rich-text tag (source regex tag names are ASCII),
    // so it survives stripping and NFKC unchanged.
    assert_eq!(normalize_title("<あ>"), "<あ>");
    assert_eq!(normalize_title("<π>hello"), "<π>hello");
    assert_eq!(normalize_title("題<あいことば>です"), "題<あいことば>です");
}

const CAP: u64 = 3800 * 1024 * 1024;

#[test]
fn allocate_exact_fill_rolls_to_next_slot() {
    assert_eq!(allocate(&[CAP, 1], 3800, 1).unwrap(), vec![1, 2]);
    assert_eq!(allocate(&[CAP, 1], 3800, 7).unwrap(), vec![7, 8]);
}

#[test]
fn allocate_packing_and_oversize_single() {
    // Small bundles share a slot.
    assert_eq!(allocate(&[10, 20, 30], 3800, 3).unwrap(), vec![3, 3, 3]);
    // A bundle larger than cap alone still lands in the empty slot
    // (tja_to_switch.ps1:758 guard `slotBytes -gt 0`), next bundle rolls.
    assert_eq!(allocate(&[CAP + 1, 1], 3800, 5).unwrap(), vec![5, 6]);
    assert_eq!(allocate(&[], 3800, 1).unwrap(), Vec::<u32>::new());
}

#[test]
fn allocate_slot_98_boundary_and_overflow() {
    assert_eq!(allocate(&[CAP, 1], 3800, 97).unwrap(), vec![97, 98]);
    assert!(allocate(&[CAP, 1], 3800, 98).is_err());
    // 99 slot-filling bundles need a 99th slot; overflow is an error.
    assert!(allocate(&vec![CAP; 99], 3800, 1).is_err());
    // Invalid start slots are rejected (tja_to_switch.ps1:44-46).
    assert!(allocate(&[1], 3800, 0).is_err());
    assert!(allocate(&[1], 3800, 99).is_err());
}

#[test]
fn allocate_with_initial_used_counts_preexisting_bytes() {
    // Incremental packing pin (tja_to_switch.ps1:518-552, 758-765):
    // bytes already on disk count toward the 3800 MB cap.
    // Slot 1 already holds CAP-10: a 20-byte bundle no longer fits and
    // rolls to slot 2; the next 20-byte bundle shares slot 2.
    assert_eq!(
        allocate_with_initial_used(&[20, 20], 3800, 1, &[(1, CAP - 10)]).unwrap(),
        vec![2, 2]
    );
    // A bundle that exactly fills the remaining space stays.
    assert_eq!(
        allocate_with_initial_used(&[10, 1], 3800, 5, &[(5, CAP - 10)]).unwrap(),
        vec![5, 6]
    );
    // No initial bytes behaves like allocate.
    assert_eq!(
        allocate_with_initial_used(&[10, 20], 3800, 3, &[]).unwrap(),
        allocate(&[10, 20], 3800, 3).unwrap()
    );
}

#[test]
fn allocate_with_initial_used_skips_full_start_slots() {
    // tja_to_switch.ps1:548-552: while used >= cap, advance before
    // placing anything (unlike the per-bundle `>` rollover rule).
    assert_eq!(
        allocate_with_initial_used(&[1], 3800, 1, &[(1, CAP), (2, CAP)]).unwrap(),
        vec![3]
    );
    // Over-cap pre-existing usage also skips.
    assert_eq!(
        allocate_with_initial_used(&[1], 3800, 1, &[(1, CAP + 5)]).unwrap(),
        vec![2]
    );
    // Duplicate entries: last wins (script map assignment).
    assert_eq!(
        allocate_with_initial_used(&[1], 3800, 1, &[(1, CAP), (1, 0)]).unwrap(),
        vec![1]
    );
}

#[test]
fn allocate_with_initial_used_oversize_bundle_lands_alone() {
    // A bundle larger than the cap lands alone in a fresh slot
    // (tja_to_switch.ps1:758 `slotBytes -gt 0` guard), here slot 2
    // because slot 1 already holds 100 bytes; the next bundle rolls on.
    assert_eq!(
        allocate_with_initial_used(&[CAP + 1, 1], 3800, 1, &[(1, 100)]).unwrap(),
        vec![2, 3]
    );
    // Rolling into a later pre-filled slot keeps its existing bytes:
    // slot 2 already holds CAP-5, so a 10-byte bundle passes through to 3.
    assert_eq!(
        allocate_with_initial_used(&[10], 3800, 1, &[(1, CAP - 1), (2, CAP - 5)]).unwrap(),
        vec![3]
    );
}

#[test]
fn allocate_with_initial_used_overflow_and_invalid() {
    // Slot 98 already full: initial skip needs slot 99 -> error.
    assert!(allocate_with_initial_used(&[1], 3800, 98, &[(98, CAP)]).is_err());
    // Packing rolls past 98 -> error, never a wrap.
    assert!(allocate_with_initial_used(&[CAP, 1], 3800, 98, &[]).is_err());
    assert!(allocate_with_initial_used(&[1], 3800, 0, &[]).is_err());
    assert!(allocate_with_initial_used(&[1], 3800, 99, &[]).is_err());
    // cap 0: script's initial `>=` skip runs off the end and throws.
    assert!(allocate_with_initial_used(&[], 0, 1, &[]).is_err());
}

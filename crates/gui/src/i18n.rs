//! UI strings, ported from the `$script:i18n` dictionaries of
//! `tja_to_switch_gui.ps1:493-614`.
//!
//! The dictionaries are fully split: Japanese screens show only
//! Japanese and English screens only English (no bilingual labels).
//!
//! The eight log-only keys (`LogLoaded`, `LogUnconv`, `LogDoneOk`,
//! `LogDoneCode`, `LogStopped`, `WarnTjaNotFound`, `WarnNoHash`,
//! `WarnMusicFail`) exist only in the English map, exactly as in the
//! PowerShell dictionaries: logs are read through [`log_tr`], which
//! reads only English, so Japanese log entries would never be shown.
//!
//! Placeholders keep the PowerShell `-f` form (`{0}`, `{1}`); callers
//! substitute with `str::replace`.

use std::collections::HashMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lang {
    Ja,
    En,
}

impl Lang {
    pub fn from_code(code: &str) -> Lang {
        if code.eq_ignore_ascii_case("en") {
            Lang::En
        } else {
            Lang::Ja
        }
    }
}

/// Japanese strings (`tja_to_switch_gui.ps1:494-549`, plus Japanese
/// entries for the eight log-only keys; see the module docs).
const JA_ENTRIES: &[(&str, &str)] = &[
    ("FormTitle", "ドンダフルフェスティバル 譜面変換ツール"),
    ("GrpPaths", "パス設定"),
    ("LblSource", "譜面フォルダ:"),
    ("LblBase", "ベースアセット:"),
    ("LblOutput", "出力先:"),
    ("LblSD", "SDカード同期先 (任意):"),
    ("Browse", "参照..."),
    ("GrpSongs", "変換する曲を選択"),
    ("LblSearch", "検索:"),
    ("Reload", "再読込"),
    ("CheckAll", "表示分を全選択"),
    ("UncheckAll", "全解除"),
    ("SelectUnconv", "未変換のみ選択"),
    ("ColTitle", "曲名"),
    ("ColGenre", "ジャンル / 親フォルダ"),
    ("ColPath", "ファイルパス"),
    ("GrpOpts", "変換オプション (独立キャッシュ方式 / 4ギガバイト自動分割)"),
    ("LblTid", "タイトルID:"),
    ("SkipPreview", "プレビュー音源を省略 (高速)"),
    ("Force", "強制再変換"),
    ("Reset", "出力データベースを初期化"),
    ("LblStartSlot", "開始スロット:"),
    ("LblMaxSlotMB", "スロット上限:"),
    ("LblStartUid", "開始ID:"),
    ("LblMaxUid", "上限ID:"),
    ("LblParallel", "並列数:"),
    ("SkipDuplicates", "重複曲をスキップ (既存/同名)"),
    ("ExcludeNonStd", "道場・タワー・ジャンル不明を除外"),
    ("Note", "※ 独立モード: 本編曲と選択した譜面のみ出力し、3,800メガバイトごとにキャッシュファイルへ自動分割します。"),
    ("BtnRun", "変換を実行"),
    ("BtnStop", "中止"),
    ("BtnOpenOut", "出力フォルダを開く"),
    ("BtnOpenCache", "キャッシュを開く"),
    ("StatusIdle", "待機中"),
    ("StatusStarting", "変換開始..."),
    ("StatusDone", "完了"),
    ("StatusCodeFmt", "完了 (コード: {0})"),
    ("StatusSongs", "曲"),
    ("CountFmt", "選択: {0} / {1} 曲"),
    ("WarnNoSong", "変換する曲を1つ以上チェックしてください。"),
    ("ConfirmTitle", "確認"),
    ("InfoTitle", "情報"),
    ("NoOutDir", "出力フォルダがまだ作成されていません: {0}"),
    ("NoCacheDir", "キャッシュフォルダがまだ作成されていません: {0}"),
    ("LblLang", "言語:"),
    ("LangJa", "日本語"),
    ("LangEn", "英語"),
    ("LblTheme", "テーマ:"),
    ("ThemeSystem", "システム"),
    ("ThemeLight", "ライト"),
    ("ThemeDark", "ダーク"),
    ("TidJp", "0100BCA0135A0000 (日本版)"),
    ("TidUsEu", "01006B0016AD6000 (北米・欧州版)"),
    ("TidAsia", "01002460135A4000 (アジア版)"),
    ("BrowseSource", "譜面フォルダを選択"),
    ("BrowseBase", "ベースアセットを含むフォルダを選択"),
    ("BrowseOutput", "出力先フォルダを選択"),
    ("BrowseSD", "SDカードのルート (例: E:\\) を選択"),
];

/// English strings (`tja_to_switch_gui.ps1:550-613`).
const EN_ENTRIES: &[(&str, &str)] = &[
    ("FormTitle", "shimix - TJA -> Switch (Rhythm Festival) Converter - By shimi"),
    ("GrpPaths", "Path Settings"),
    ("LblSource", "TJA Songs Folder:"),
    ("LblBase", "Base Assets:"),
    ("LblOutput", "Output Folder:"),
    ("LblSD", "SD Sync Drive (Opt):"),
    ("Browse", "Browse..."),
    ("GrpSongs", "Select Songs to Convert"),
    ("LblSearch", "Search:"),
    ("Reload", "Reload"),
    ("CheckAll", "Select Visible"),
    ("UncheckAll", "Clear All"),
    ("SelectUnconv", "Select Unconverted"),
    ("ColTitle", "Song Title"),
    ("ColGenre", "Genre / Folder"),
    ("ColPath", "File Path"),
    ("GrpOpts", "Conversion Options (Standalone Cache / Auto 4GB Split)"),
    ("LblTid", "Title ID:"),
    ("SkipPreview", "Skip Preview Audio (Fast)"),
    ("Force", "Force Rebuild"),
    ("Reset", "Reset Output DB"),
    ("LblStartSlot", "Start Slot:"),
    ("LblMaxSlotMB", "Max Slot (MB):"),
    ("LblStartUid", "Start ID:"),
    ("LblMaxUid", "Max ID:"),
    ("LblParallel", "Threads:"),
    ("SkipDuplicates", "Skip Duplicate Titles"),
    ("ExcludeNonStd", "Exclude Dojo / Tower / Unknown"),
    ("Note", "* Standalone mode: exports base game + selected TJAs, splitting into cache files every 3,800 MB."),
    ("BtnRun", "Convert"),
    ("BtnStop", "Stop"),
    ("BtnOpenOut", "Open Output"),
    ("BtnOpenCache", "Open Cache"),
    ("StatusIdle", "Idle"),
    ("StatusStarting", "Starting..."),
    ("StatusDone", "Done"),
    ("StatusCodeFmt", "Done (Code: {0})"),
    ("StatusSongs", "songs"),
    ("CountFmt", "Selected: {0} / {1}"),
    ("WarnNoSong", "Please check at least one song to convert."),
    ("ConfirmTitle", "Confirm"),
    ("InfoTitle", "Info"),
    ("NoOutDir", "Output folder does not exist yet: {0}"),
    ("NoCacheDir", "Cache Data folder does not exist yet: {0}"),
    ("LogLoaded", "[INFO] Loaded {0} .tja file(s)."),
    ("LogUnconv", "[INFO] Selected {0} unconverted song(s). (Duplicate titles will be skipped during conversion.)"),
    ("LogDoneOk", "=== Conversion completed successfully ==="),
    ("LogDoneCode", "=== Process finished (ExitCode: {0}) ==="),
    ("LogStopped", "[INFO] Cancelled by user."),
    ("LblLang", "Language:"),
    ("LangJa", "Japanese"),
    ("LangEn", "English"),
    ("LblTheme", "Theme:"),
    ("ThemeSystem", "System"),
    ("ThemeLight", "Light"),
    ("ThemeDark", "Dark"),
    ("TidJp", "0100BCA0135A0000 (JP)"),
    ("TidUsEu", "01006B0016AD6000 (US/EU)"),
    ("TidAsia", "01002460135A4000 (ASIA)"),
    ("BrowseSource", "Select TJA songs folder"),
    ("BrowseBase", "Select folder with base assets"),
    ("BrowseOutput", "Select output folder"),
    ("BrowseSD", "Select Switch SD card root (e.g. E:\\)"),
    ("WarnTjaNotFound", "[WARN] TJA folder not found: {0}"),
    ("WarnNoHash", "[WARN] MurmurHash2 unavailable; skipping unconverted detection."),
    ("WarnMusicFail", "[WARN] Failed to load musicdata.unity3d: {0}"),
];

/// Materialized Japanese map (parity audits and tests; the UI
/// itself looks entries up in place via [`tr`]).
#[allow(dead_code)]
pub fn ja_map() -> HashMap<&'static str, &'static str> {
    JA_ENTRIES.iter().copied().collect()
}

/// Materialized English map (see [`ja_map`]).
#[allow(dead_code)]
pub fn en_map() -> HashMap<&'static str, &'static str> {
    EN_ENTRIES.iter().copied().collect()
}

fn lookup<'a>(entries: &'static [(&'static str, &'static str)], key: &'a str) -> &'a str {
    entries
        .iter()
        .find(|(k, _)| *k == key)
        .map(|(_, v)| *v)
        .unwrap_or(key)
}

/// `Tr` of the PowerShell GUI: string for the current language,
/// falling back to the key itself when missing.
pub fn tr(lang: Lang, key: &str) -> &str {
    match lang {
        Lang::Ja => lookup(JA_ENTRIES, key),
        Lang::En => lookup(EN_ENTRIES, key),
    }
}

/// `LogTr` of the PowerShell GUI: log lines always come from the
/// English map, regardless of the UI language.
pub fn log_tr(key: &str) -> &str {
    lookup(EN_ENTRIES, key)
}

/// True when `text` contains Japanese kana, CJK ideographs, or
/// halfwidth katakana (the ranges the PowerShell `-TestMode`
/// self-check scans the log for, plus CJK punctuation).
pub fn contains_japanese(text: &str) -> bool {
    text.chars().any(|c| {
        ('\u{3000}'..='\u{303f}').contains(&c)
            || ('\u{3040}'..='\u{30ff}').contains(&c)
            || ('\u{3400}'..='\u{9fff}').contains(&c)
            || ('\u{ff66}'..='\u{ff9f}').contains(&c)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Log-only keys exist only in the English map (see module docs).
    const LOG_ONLY_KEYS: [&str; 8] = [
        "LogLoaded",
        "LogUnconv",
        "LogDoneOk",
        "LogDoneCode",
        "LogStopped",
        "WarnTjaNotFound",
        "WarnNoHash",
        "WarnMusicFail",
    ];

    #[test]
    fn every_key_exists_in_both_maps_except_log_only() {
        let ja = ja_map();
        let en = en_map();
        assert_eq!(
            ja.len() + LOG_ONLY_KEYS.len(),
            en.len(),
            "ja/en key counts differ beyond the log-only keys"
        );
        for key in ja.keys() {
            assert!(en.contains_key(*key), "key {key} missing from en map");
        }
        for key in en.keys() {
            assert!(
                ja.contains_key(*key) || LOG_ONLY_KEYS.contains(key),
                "key {key} missing from ja map"
            );
        }
        for key in LOG_ONLY_KEYS {
            assert!(!ja.contains_key(key), "log-only key {key} in ja map");
            assert!(
                en.contains_key(key),
                "log-only key {key} missing from en map"
            );
        }
    }

    #[test]
    fn no_japanese_in_english_values() {
        for (key, value) in en_map() {
            assert!(
                !contains_japanese(value),
                "English value for {key} contains Japanese: {value}"
            );
        }
    }

    #[test]
    fn no_english_word_of_3_or_more_letters_in_japanese_values() {
        // A token counts as an English word when it is entirely ASCII
        // letters and at least 3 letters long. Alphanumeric tokens that
        // mix digits (e.g. hex Title IDs) or Japanese characters are
        // not English words.
        let mut offenders = Vec::new();
        for (key, value) in ja_map() {
            for token in value.split(|c: char| !c.is_alphanumeric()) {
                if token.len() >= 3 && token.chars().all(|c| c.is_ascii_alphabetic()) {
                    offenders.push(format!("{key}: {token}"));
                }
            }
        }
        assert!(
            offenders.is_empty(),
            "Japanese values contain English words: {offenders:?}"
        );
    }

    #[test]
    fn log_values_are_read_only_from_the_english_map() {
        let en = en_map();
        let ja = ja_map();
        for key in LOG_ONLY_KEYS {
            assert_eq!(log_tr(key), en[key], "log_tr({key}) must read the en map");
            assert!(
                !ja.contains_key(key),
                "log-only key {key} must not exist in the ja map"
            );
            // tr() in Japanese mode falls back to the key itself,
            // proving there is no Japanese log value to read.
            assert_eq!(tr(Lang::Ja, key), key);
        }
        assert_eq!(tr(Lang::En, "LogLoaded"), en["LogLoaded"]);
    }
}

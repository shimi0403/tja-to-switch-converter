//! Command-line arguments: same parameter set and defaults as the
//! `param()` block of `tja_to_switch.ps1:1-28` (25 named parameters;
//! `KeepExternalSongs` also carries the PowerShell alias
//! `KeepShinUltramix`).
//!
//! Invocation forms: the PowerShell tool (and the GUI that drives it)
//! uses single-dash long names (`-SourceDir X`), and PowerShell also
//! accepts `-Switch:$true/$false`. [`parse_args_from`] normalizes those
//! forms to clap's `--long` syntax before parsing, so both
//! `-SourceDir X` and `--source-dir X` / `--SourceDir X` work. Unknown
//! single-dash tokens pass through untouched and fail in clap.

use std::ffi::OsString;
use std::path::PathBuf;

use clap::error::Error as ClapError;
use clap::{ArgAction, Parser, ValueEnum};

/// Target game version; selects the standalone base ReadAssets folder
/// (`switch_base_readassets[_jp7|_us7|_asia62]`) next to the executable.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum GameVersion {
    Jp62,
    Jp7,
    Us7,
    Asia62,
}

impl GameVersion {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Jp62 => "JP62",
            Self::Jp7 => "JP7",
            Self::Us7 => "US7",
            Self::Asia62 => "ASIA62",
        }
    }

    pub fn base_dir_name(&self) -> &'static str {
        match self {
            Self::Jp62 => "switch_base_readassets",
            Self::Jp7 => "switch_base_readassets_jp7",
            Self::Us7 => "switch_base_readassets_us7",
            Self::Asia62 => "switch_base_readassets_asia62",
        }
    }

    pub fn is_jp62(&self) -> bool {
        matches!(self, Self::Jp62)
    }
}

impl std::fmt::Display for GameVersion {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

/// All 25 parameters of `tja_to_switch.ps1:1-28`, with the same defaults.
/// `source_dir` is required (Task 4 brief Step 1 pins a parse error when
/// it is missing); the PowerShell default of deriving it from the game
/// root is intentionally not reproduced.
#[derive(Debug, Clone, PartialEq, Parser)]
#[command(
    name = "tja-to-switch",
    version,
    about = "Convert TJA songs to Switch (Atmosphere RomFS + SDCache) format"
)]
pub struct Args {
    #[arg(
        long = "source-dir",
        visible_alias = "SourceDir",
        required = true,
        value_name = "DIR",
        help = "Folder containing TJA songs (searched recursively)"
    )]
    pub source_dir: PathBuf,
    #[arg(
        long = "base-read-assets-dir",
        visible_alias = "BaseReadAssetsDir",
        value_name = "DIR",
        help = "Base ReadAssets folder containing musicdata.unity3d; empty = auto-detect"
    )]
    pub base_read_assets_dir: Option<PathBuf>,
    #[arg(
        long = "output-dir",
        visible_alias = "OutputDir",
        value_name = "DIR",
        help = "Output root folder; empty = switch_output next to the executable"
    )]
    pub output_dir: Option<PathBuf>,
    #[arg(
        long = "title-id",
        visible_alias = "TitleId",
        default_value = "0100BCA0135A0000",
        help = "Target title ID (16 hex digits)"
    )]
    pub title_id: String,
    #[arg(
        long = "game-version",
        visible_alias = "GameVersion",
        default_value = "jp62",
        ignore_case = true,
        value_name = "VERSION",
        help = "Target game version for base ReadAssets selection (JP62/JP7/US7/ASIA62)"
    )]
    pub game_version: GameVersion,
    #[arg(
        long = "start-unique-id",
        visible_alias = "StartUniqueId",
        default_value_t = 0,
        help = "First UniqueId to try for new songs"
    )]
    pub start_unique_id: u32,
    #[arg(
        long = "max-unique-id",
        visible_alias = "MaxUniqueId",
        default_value_t = 9999,
        help = "Highest UniqueId available for new songs"
    )]
    pub max_unique_id: u32,
    #[arg(
        long = "start-cache-slot",
        visible_alias = "StartCacheSlot",
        default_value_t = 1,
        help = "First SDCache slot to write (1..=98)"
    )]
    pub start_cache_slot: u32,
    #[arg(
        long = "max-slot-mb",
        visible_alias = "MaxSlotMB",
        default_value_t = 3800,
        value_name = "MB",
        help = "Maximum size of one SDCache slot in megabytes"
    )]
    pub max_slot_mb: u64,
    #[arg(
        long = "max-parallel",
        visible_alias = "MaxParallel",
        default_value_t = 0,
        help = "Conversion parallelism; 0 = auto (min(cores, 12))"
    )]
    pub max_parallel: u32,
    #[arg(
        long = "pack-name",
        visible_alias = "PackName",
        default_value = "shimix",
        help = "Pack name shown on the title screen credit"
    )]
    pub pack_name: String,
    #[arg(
        long = "credit-name",
        visible_alias = "CreditName",
        default_value = "shimi",
        help = "Credit name shown on the title screen"
    )]
    pub credit_name: String,
    #[arg(
        long = "dlc-key",
        visible_alias = "DlcKey",
        default_value = "HkX8sA53LnJi",
        help = "DLC key written into songdata entries"
    )]
    pub dlc_key: String,
    #[arg(
        long = "filter",
        visible_alias = "Filter",
        default_value = "",
        help = "Only convert TJA files whose path contains this text"
    )]
    pub filter: String,
    #[arg(
        long = "limit",
        visible_alias = "Limit",
        default_value_t = 0,
        help = "Convert at most this many TJA files; 0 = no limit"
    )]
    pub limit: u64,
    #[arg(
        long = "tja-list-file",
        visible_alias = "TjaListFile",
        value_name = "FILE",
        help = "Text file with one TJA path per line instead of scanning SourceDir"
    )]
    pub tja_list_file: Option<PathBuf>,
    #[arg(long = "reset", visible_alias = "Reset", action = ArgAction::SetTrue, help = "Rebuild from base bundles and clear previously generated cache slots")]
    pub reset: bool,
    #[arg(long = "force", visible_alias = "Force", action = ArgAction::SetTrue, help = "Re-convert songs that are already converted")]
    pub force: bool,
    #[arg(long = "skip-preview-audio", visible_alias = "SkipPreviewAudio", action = ArgAction::SetTrue, help = "Do not generate preview (presong) audio")]
    pub skip_preview_audio: bool,
    #[arg(long = "allow-duplicates", visible_alias = "AllowDuplicates", action = ArgAction::SetTrue, help = "Allow songs whose normalized title already exists")]
    pub allow_duplicates: bool,
    #[arg(long = "include-non-standard", visible_alias = "IncludeNonStandard", action = ArgAction::SetTrue, help = "Include excluded genres (dojo/tower/unknown)")]
    pub include_non_standard: bool,
    #[arg(long = "keep-external-songs", visible_aliases = ["KeepExternalSongs", "KeepShinUltramix"], action = ArgAction::SetTrue, help = "Keep external cache songs from the base bundles (non-standalone mode)")]
    pub keep_external_songs: bool,
    #[arg(long = "fast-mode", visible_alias = "FastMode", action = ArgAction::SetTrue, help = "Fast mode (implies -SkipPreviewAudio)")]
    pub fast_mode: bool,
    #[arg(long = "skip2p-fumen", visible_alias = "Skip2PFumen", action = ArgAction::SetTrue, help = "Do not duplicate charts for player 2")]
    pub skip2p_fumen: bool,
    #[arg(long = "skip-practice-csv", visible_alias = "SkipPracticeCsv", action = ArgAction::SetTrue, help = "Do not embed practice CSVs in song bundles")]
    pub skip_practice_csv: bool,
    #[arg(
        long = "sync-to-sd",
        visible_alias = "SyncToSD",
        value_name = "DIR",
        help = "Also copy the RomFS output to this SD card root via robocopy"
    )]
    pub sync_to_sd: Option<PathBuf>,
}

/// Parse arguments, accepting the PowerShell invocation forms
/// (`-SourceDir X`, `-Reset:$false`) in addition to clap's `--long`.
pub fn parse_args_from<I, T>(args: I) -> Result<Args, ClapError>
where
    I: IntoIterator<Item = T>,
    T: Into<OsString>,
{
    let normalized: Vec<OsString> = args
        .into_iter()
        .filter_map(|a| normalize_token(a.into()))
        .collect();
    Args::try_parse_from(normalized)
}

/// Switch names recognized for the PowerShell `-Switch:$true/$false`
/// form (lower-cased; both kebab and PowerShell spellings).
const SWITCH_NAMES: &[&str] = &[
    "reset",
    "force",
    "skip-preview-audio",
    "skippreviewaudio",
    "allow-duplicates",
    "allowduplicates",
    "include-non-standard",
    "includenonstandard",
    "keep-external-songs",
    "keepexternalsongs",
    "keepshinultramix",
    "fast-mode",
    "fastmode",
    "skip2p-fumen",
    "skip2pfumen",
    "skip-practice-csv",
    "skippracticecsv",
];

/// Every known long name (lower-cased), kebab and PowerShell spellings.
const KNOWN_NAMES: &[&str] = &[
    "source-dir",
    "sourcedir",
    "base-read-assets-dir",
    "basereadassetsdir",
    "output-dir",
    "outputdir",
    "title-id",
    "titleid",
    "game-version",
    "gameversion",
    "start-unique-id",
    "startuniqueid",
    "max-unique-id",
    "maxuniqueid",
    "start-cache-slot",
    "startcacheslot",
    "max-slot-mb",
    "maxslotmb",
    "max-parallel",
    "maxparallel",
    "pack-name",
    "packname",
    "credit-name",
    "creditname",
    "dlc-key",
    "dlckey",
    "filter",
    "limit",
    "tja-list-file",
    "tjalistfile",
    "sync-to-sd",
    "synctosd",
];

fn normalize_token(token: OsString) -> Option<OsString> {
    let Some(text) = token.to_str().map(str::to_owned) else {
        return Some(token);
    };
    normalize_token_str(&text).map(Into::into)
}

/// Returns the rewritten token, or `None` to drop it (`-Switch:$false`).
fn normalize_token_str(text: &str) -> Option<String> {
    // Only single-dash long-ish tokens are rewritten. `-h`/`-V`, `--x`
    // and plain values (including negative numbers like `-1`) pass
    // through untouched.
    let Some(rest) = text.strip_prefix('-') else {
        return Some(text.to_owned());
    };
    if rest.is_empty() || rest.starts_with('-') {
        return Some(text.to_owned());
    }
    let (name, tail) = match rest.find(['=', ':']) {
        Some(pos) => (&rest[..pos], &rest[pos..]),
        None => (rest, ""),
    };
    let lower = name.to_lowercase();
    let is_switch = SWITCH_NAMES.contains(&lower.as_str());
    let looks_like_long = name.len() >= 2 && name.chars().next().is_some_and(|c| c.is_alphabetic());
    if !is_switch && !KNOWN_NAMES.contains(&lower.as_str()) && !looks_like_long {
        return Some(text.to_owned());
    }
    if is_switch {
        if let Some(value) = tail.strip_prefix(':') {
            let value = value.strip_prefix('$').unwrap_or(value);
            match value.to_lowercase().as_str() {
                "false" => return None, // drop the token entirely
                "true" => return Some(format!("--{name}")),
                _ => return Some(format!("--{name}{tail}")),
            }
        }
    }
    Some(format!("-{text}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalize_cases() {
        assert_eq!(
            normalize_token_str("-SourceDir").as_deref(),
            Some("--SourceDir")
        );
        assert_eq!(
            normalize_token_str("-SourceDir=Foo").as_deref(),
            Some("--SourceDir=Foo")
        );
        assert_eq!(normalize_token_str("-Reset:false"), None);
        assert_eq!(
            normalize_token_str("-Reset:true").as_deref(),
            Some("--Reset")
        );
        assert_eq!(normalize_token_str("-Reset:$false"), None);
        assert_eq!(normalize_token_str("-Reset:$False"), None);
        assert_eq!(normalize_token_str("-Reset:False"), None);
        assert_eq!(
            normalize_token_str("-Reset:$true").as_deref(),
            Some("--Reset")
        );
        // Unknown long-ish names are rewritten too, so clap's error
        // names the full flag instead of a one-letter short cluster.
        assert_eq!(
            normalize_token_str("-NopeFlag").as_deref(),
            Some("--NopeFlag")
        );
        // Untouched: shorts, double dash, values, negative numbers.
        for t in ["-h", "-V", "--help", "-1", "value", "-"] {
            assert_eq!(normalize_token_str(t).as_deref(), Some(t), "{t}");
        }
    }
}

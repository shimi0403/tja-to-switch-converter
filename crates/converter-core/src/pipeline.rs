//! Conversion pipeline: port of the three phases in
//! `tja_to_switch.ps1` (setup/metadata preparation ~185-516, slot scan
//! ~518-552, discovery ~554-575, pre-scan/filter ~583-719, bridge
//! conversion ~721-730 + `ParallelSongConverter.ConvertAll` bundle
//! layout, slot assignment + metadata edits ~732-891, summary + SD
//! sync ~893-914). Game-DLL work goes through the .NET bridge
//! (`BRIDGE_DLL` env var, JSON-line protocol; see
//! `crates/bridge/README.md`).

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fmt;
use std::fs;
use std::io::{BufRead, BufReader, BufWriter, Read, Write};
use std::path::{Component, Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use serde_json::{json, Map, Value};
use unityfs::{read_bundle, write_bundle, BundleAsset, BundleData};

use crate::metadata::{
    genre_no, is_excluded, is_excluded_candidate, normalize_title, song_id, strip_rich_tags,
};
use crate::progress::Progress;
use crate::slots::{allocate_with_initial_used, SlotError};

/// Target game version; selects the standalone base ReadAssets folder
/// (`switch_base_readassets[_jp7|_us7|_asia62]`) next to the executable.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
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

impl fmt::Display for GameVersion {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// One conversion run's configuration (mirrors the former CLI args;
/// GUI builds it directly from its fields).
#[derive(Debug, Clone)]
pub struct Config {
    pub source_dir: PathBuf,
    pub base_read_assets_dir: Option<PathBuf>,
    pub output_dir: Option<PathBuf>,
    pub title_id: String,
    pub game_version: GameVersion,
    pub start_unique_id: u32,
    pub max_unique_id: u32,
    pub start_cache_slot: u32,
    pub max_slot_mb: u64,
    pub max_parallel: u32,
    pub pack_name: String,
    pub credit_name: String,
    pub dlc_key: String,
    pub filter: String,
    pub limit: u64,
    pub tja_list_file: Option<PathBuf>,
    pub reset: bool,
    pub force: bool,
    pub skip_preview_audio: bool,
    pub allow_duplicates: bool,
    pub include_non_standard: bool,
    pub keep_external_songs: bool,
    pub fast_mode: bool,
    pub skip2p_fumen: bool,
    pub skip_practice_csv: bool,
    pub sync_to_sd: Option<PathBuf>,
    /// Cooperative cancellation: when set, the run returns
    /// `PipelineError::Cancelled` at the next per-song checkpoint.
    pub cancel: Option<Arc<AtomicBool>>,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            source_dir: PathBuf::new(),
            base_read_assets_dir: None,
            output_dir: None,
            title_id: "0100BCA0135A0000".to_owned(),
            game_version: GameVersion::Jp62,
            start_unique_id: 0,
            max_unique_id: 9999,
            start_cache_slot: 1,
            max_slot_mb: 3800,
            max_parallel: 0,
            pack_name: "shimix".to_owned(),
            credit_name: "shimi".to_owned(),
            dlc_key: "HkX8sA53LnJi".to_owned(),
            filter: String::new(),
            limit: 0,
            tja_list_file: None,
            reset: false,
            force: false,
            skip_preview_audio: false,
            allow_duplicates: false,
            include_non_standard: false,
            keep_external_songs: false,
            fast_mode: false,
            skip2p_fumen: false,
            skip_practice_csv: false,
            sync_to_sd: None,
            cancel: None,
        }
    }
}

/// Events streamed to the caller (GUI) during a run.
#[derive(Debug, Clone)]
pub enum PipelineEvent {
    Log(String),
    Progress { cur: u32, total: u32 },
}

macro_rules! pln {
    ($tx:expr, $($arg:tt)*) => {{
        let _ = $tx.send(PipelineEvent::Log(format!($($arg)*)));
    }};
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Summary {
    pub converted: usize,
    /// Skipped(existing) + Skipped(duplicate) from the old script's
    /// summary line. Genre-excluded and failed songs are not counted
    /// here (the old script reports them separately / not at all).
    pub skipped: usize,
    /// SDCache slots present in the output cache that have a directory.
    pub slots: Vec<u32>,
}

#[derive(Debug)]
pub enum PipelineError {
    /// Bridge DLL not configured/reachable. The message names
    /// `BRIDGE_DLL` so the smoke-test failure mode is unambiguous.
    MissingBridge(String),
    /// Bridge protocol or response failure.
    Bridge(String),
    InvalidTitleId(String),
    InvalidStartCacheSlot(u32),
    /// No `musicdata.unity3d` found under any candidate base directory.
    MissingBaseReadAssets(String),
    SourceDirNotFound(PathBuf),
    Slots(SlotError),
    /// Cooperative cancellation via `Config::cancel`.
    Cancelled,
    /// Malformed metadata bundle/JSON.
    Metadata(String),
    Io(std::io::Error),
    Bundle(unityfs::bundle::BundleError),
}

impl fmt::Display for PipelineError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            PipelineError::MissingBridge(m) => write!(f, "{m}"),
            PipelineError::Bridge(m) => write!(f, "bridge error: {m}"),
            PipelineError::InvalidTitleId(t) => {
                write!(f, "invalid TitleId '{t}': expected 16 hex digits")
            }
            PipelineError::InvalidStartCacheSlot(s) => {
                write!(f, "StartCacheSlot must be between 1 and 98 (got {s}).")
            }
            PipelineError::MissingBaseReadAssets(m) => write!(f, "{m}"),
            PipelineError::SourceDirNotFound(p) => {
                write!(f, "SourceDir not found or not a directory: {}", p.display())
            }
            PipelineError::Slots(e) => write!(f, "{e}"),
            PipelineError::Cancelled => write!(f, "conversion cancelled"),
            PipelineError::Metadata(m) => write!(f, "invalid metadata: {m}"),
            PipelineError::Io(e) => write!(f, "I/O error: {e}"),
            PipelineError::Bundle(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for PipelineError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            PipelineError::Slots(e) => Some(e),
            PipelineError::Io(e) => Some(e),
            PipelineError::Bundle(e) => Some(e),
            _ => None,
        }
    }
}

impl From<std::io::Error> for PipelineError {
    fn from(e: std::io::Error) -> Self {
        PipelineError::Io(e)
    }
}

impl From<unityfs::bundle::BundleError> for PipelineError {
    fn from(e: unityfs::bundle::BundleError) -> Self {
        PipelineError::Bundle(e)
    }
}

impl From<SlotError> for PipelineError {
    fn from(e: SlotError) -> Self {
        PipelineError::Slots(e)
    }
}

const MANAGED_BUNDLES: [&str; 4] = [
    "musicdata.unity3d",
    "songdata.unity3d",
    "worddata.unity3d",
    "initialpossessiondata.unity3d",
];

/// Paths are `Option<PathBuf>` in clap: absent or empty means unset
/// (the PowerShell `""` defaults).
fn opt_path(p: &Option<PathBuf>) -> Option<&Path> {
    p.as_deref().filter(|p| !p.as_os_str().is_empty())
}

fn exe_dir() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(Path::to_path_buf))
        .unwrap_or_else(|| PathBuf::from("."))
}

/// A directory is a game root when it contains both `TekaSongs`
/// and `BepInEx` (`tja_to_switch.ps1:38-42`).
fn is_game_root_dir(path: &Path) -> bool {
    path.join("TekaSongs").is_dir() && path.join("BepInEx").is_dir()
}

/// Upward walk from the executable directory's parent, at most 4
/// levels (unchanged `tja_to_switch.ps1:38-42` behaviour). Returns
/// the final candidate plus whether any candidate had the markers;
/// when none did, the final candidate is the previous bogus result.
fn walk_game_root_from<F: Fn(&Path) -> bool>(
    exe_dir: &Path,
    is_game_root: &F,
) -> (PathBuf, Option<PathBuf>) {
    let mut root = exe_dir
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_else(|| PathBuf::from("."));
    for _ in 0..4 {
        if is_game_root(&root) {
            return (root.clone(), Some(root));
        }
        match root.parent() {
            Some(parent) => root = parent.to_path_buf(),
            None => break,
        }
    }
    (root.clone(), None)
}

/// Game-root precedence (same env-first pattern as bridge
/// resolution):
/// 1. `$GAME_ROOT` when set and containing both markers;
/// 2. the upward walk from the exe location, when it finds markers;
/// 3. `$GAME_ROOT` when set but marker-less and the walk found
///    nothing (explicit setting beats the bogus walk result);
/// 4. the walk result (bogus when nothing matched, as before).
///
/// Only used to locate the optional Steam ReadAssets merge inputs;
/// a bogus result simply finds nothing.
fn resolve_game_root<F: Fn(&Path) -> bool>(
    env_root: Option<&Path>,
    exe_dir: &Path,
    is_game_root: &F,
) -> PathBuf {
    let env_root = env_root.filter(|p| !p.as_os_str().is_empty());
    if let Some(env) = env_root {
        if is_game_root(env) {
            return env.to_path_buf();
        }
    }
    let (walked, found) = walk_game_root_from(exe_dir, is_game_root);
    if found.is_some() {
        return walked;
    }
    if let Some(env) = env_root {
        return env.to_path_buf();
    }
    walked
}

fn discover_game_root() -> PathBuf {
    let env_root = std::env::var_os("GAME_ROOT")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from);
    resolve_game_root(env_root.as_deref(), &exe_dir(), &is_game_root_dir)
}

fn find_musicdata_dir(dir: &Path, depth: u32) -> Option<PathBuf> {
    if dir.join("musicdata.unity3d").is_file() {
        return Some(dir.to_path_buf());
    }
    if depth == 0 {
        return None;
    }
    let mut entries: Vec<PathBuf> = fs::read_dir(dir)
        .ok()?
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .filter(|p| p.is_dir())
        .collect();
    entries.sort();
    for sub in entries {
        if let Some(found) = find_musicdata_dir(&sub, depth - 1) {
            return Some(found);
        }
    }
    None
}

/// `Resolve-BaseReadAssetsDir` (`tja_to_switch.ps1:53-80`). The
/// recursive search is depth-limited (6) where the script is unbounded.
fn resolve_base_read_assets(
    candidate: Option<&Path>,
    exe: &Path,
    version: GameVersion,
    tx: &std::sync::mpsc::Sender<PipelineEvent>,
) -> Result<PathBuf, PipelineError> {
    let mut search: Vec<PathBuf> = Vec::new();
    if let Some(c) = candidate {
        search.push(c.to_path_buf());
    }
    let custom = exe.join(version.base_dir_name());
    if custom.is_dir() {
        search.push(custom);
    }
    // The ShinUltramix desktop fallback only carries JP62-era bundles;
    // never silently use it for JP7/US7/ASIA62.
    if version.is_jp62() {
        if let Some(profile) = std::env::var_os("USERPROFILE") {
            let desktop_shin = PathBuf::from(profile)
                .join("Desktop")
                .join("ShinUltramix-v8");
            if desktop_shin.is_dir() {
                search.push(desktop_shin);
            }
        }
    }
    for p in &search {
        if !p.is_dir() {
            continue;
        }
        if p.join("musicdata.unity3d").is_file() {
            if let Some(c) = candidate {
                if p != c {
                    pln!(
                        tx,
                        "Warning: musicdata.unity3d was not found in '{}'; falling back to '{}'.",
                        c.display(),
                        p.display()
                    );
                }
            }
            return Ok(p.clone());
        }
        if let Some(found) = find_musicdata_dir(p, 6) {
            if let Some(c) = candidate {
                if found != c && *p != c {
                    pln!(
                        tx,
                        "Warning: musicdata.unity3d was not found in '{}'; falling back to '{}'.",
                        c.display(),
                        found.display()
                    );
                }
            }
            return Ok(found);
        }
    }
    if !version.is_jp62() {
        return Err(PipelineError::MissingBaseReadAssets(format!(
            "{} base ReadAssets not found. Place {} readassets in '{}' folder next to this script, or specify -BaseReadAssetsDir.",
            version.as_str(),
            version.as_str(),
            version.base_dir_name()
        )));
    }
    Err(PipelineError::MissingBaseReadAssets(
        "Base ReadAssets directory containing musicdata.unity3d was not found. \
         Specify -BaseReadAssetsDir pointing to a readassets folder."
            .to_owned(),
    ))
}

/// Bridge siblings shipped next to this executable, in preference
/// order: the `Bridge.exe` apphost first, then `Bridge.dll`.
fn sibling_bridge_candidates(dir: &Path) -> [PathBuf; 2] {
    [dir.join("Bridge.exe"), dir.join("Bridge.dll")]
}

fn bridge_dll_path() -> Result<PathBuf, PipelineError> {
    if let Some(v) = std::env::var_os("BRIDGE_DLL").filter(|v| !v.is_empty()) {
        return Ok(PathBuf::from(v));
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            for cand in sibling_bridge_candidates(dir) {
                if cand.is_file() {
                    return Ok(cand);
                }
            }
        }
    }
    Err(PipelineError::MissingBridge(
        "BRIDGE_DLL environment variable is not set and no Bridge.exe/Bridge.dll \
         was found next to this executable; set BRIDGE_DLL to the path of the \
         .NET bridge to convert songs"
            .to_owned(),
    ))
}

/// Launch a bridge path: a `Bridge.exe` apphost runs directly;
/// a `Bridge.dll` runs under `dotnet`.
fn bridge_command(path: &Path) -> Command {
    let is_exe = path
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("exe"));
    if is_exe {
        Command::new(path)
    } else {
        let mut cmd = Command::new("dotnet");
        cmd.arg(path);
        cmd
    }
}

// ---------------------------------------------------------------------
// JSON metadata tables
// ---------------------------------------------------------------------

/// One `key: value` pair of an original JSON object, with the exact
/// source spans. Unchanged fields are re-emitted verbatim on write,
/// mirroring the PowerShell tool's `JsonNode` behavior (values parsed
/// from the base bundle keep their raw text: float digits and string
/// escapes such as `\u00A0` survive a round trip byte-identically).
struct RawField {
    key: String,
    key_span: String,
    value_span: String,
    value: Value,
}

/// One original `items` element with its source span.
struct OrigItem {
    span: String,
    value: Value,
    fields: Vec<RawField>,
}

struct JsonTable {
    root: Value,
    items: Vec<Value>,
    orig_root: Option<Vec<RawField>>,
    orig_items: Option<Vec<OrigItem>>,
}

impl JsonTable {
    fn load(bundle_path: &Path) -> Result<(JsonTable, BundleData), PipelineError> {
        let bundle = read_bundle(bundle_path)?;
        let text = extract_first_text(&bundle, bundle_path)?;
        let table = JsonTable::from_text(&text)
            .map_err(|e| PipelineError::Metadata(format!("{}: {e}", bundle_path.display())))?;
        Ok((table, bundle))
    }

    fn from_text(text: &str) -> Result<JsonTable, String> {
        let root: Value = serde_json::from_str(text).map_err(|e| e.to_string())?;
        let (items_value, root) = match root {
            Value::Object(mut map) => {
                let items = map.remove("items");
                (items, Value::Object(map))
            }
            other => {
                return Err(format!(
                    "root is {}, expected JSON object with \"items\"",
                    value_kind(&other)
                ));
            }
        };
        let items = match items_value {
            Some(Value::Array(arr)) => arr,
            _ => {
                return Err("\"items\" is missing or not an array".to_owned());
            }
        };
        // Capture raw spans for byte-preserving output. Any scan
        // failure (or span/count mismatch) disables preservation and
        // falls back to plain re-serialization.
        let orig_root = scan_object_fields(text);
        let orig_items = match (&orig_root, scan_items_spans(&orig_root)) {
            (Some(_), Some(spans)) if spans.len() == items.len() => Some(
                spans
                    .iter()
                    .map(|span| OrigItem {
                        span: span.clone(),
                        value: serde_json::from_str(span).unwrap_or(Value::Null),
                        fields: scan_object_fields(span).unwrap_or_default(),
                    })
                    .collect(),
            ),
            _ => None,
        };
        let orig_root = if orig_items.is_some() {
            orig_root
        } else {
            None
        };
        Ok(JsonTable {
            root,
            items,
            orig_root,
            orig_items,
        })
    }

    fn to_bytes(&self) -> Vec<u8> {
        if let (Some(orig_root), Some(orig_items)) = (&self.orig_root, &self.orig_items) {
            let text = self.to_text_raw(orig_root, orig_items);
            return text.into_bytes();
        }
        let mut root = self.root.clone();
        if let Value::Object(map) = &mut root {
            map.insert("items".to_owned(), Value::Array(self.items.clone()));
        }
        serde_json::to_vec(&root).unwrap_or_default()
    }

    fn to_text_raw(&self, orig_root: &[RawField], orig_items: &[OrigItem]) -> String {
        let Value::Object(root_map) = &self.root else {
            return String::new();
        };
        let mut used = vec![false; orig_items.len()];
        let items_text: Vec<String> = self
            .items
            .iter()
            .map(|item| item_text_raw(item, orig_items, &mut used))
            .collect();
        let mut parts: Vec<String> = Vec::new();
        let mut seen: HashSet<&str> = HashSet::new();
        for f in orig_root {
            seen.insert(&f.key);
            if f.key == "items" {
                parts.push(format!("{}:[{}]", f.key_span, items_text.join(",")));
            } else if let Some(current) = root_map.get(&f.key) {
                if *current == f.value {
                    parts.push(format!("{}:{}", f.key_span, f.value_span));
                } else {
                    parts.push(format!(
                        "{}:{}",
                        serde_json::to_string(&f.key).unwrap_or_default(),
                        serde_json::to_string(current).unwrap_or_default()
                    ));
                }
            }
        }
        for (key, value) in root_map.iter() {
            if !seen.contains(key.as_str()) && key != "items" {
                parts.push(format!(
                    "{}:{}",
                    serde_json::to_string(key).unwrap_or_default(),
                    serde_json::to_string(value).unwrap_or_default()
                ));
            }
        }
        format!("{{{}}}", parts.join(","))
    }
}

/// Text of one current item: verbatim original span when unchanged,
/// field-merged original when only some fields changed (matched by
/// `id`/`key` identity), else plain compact serialization (new item).
fn item_text_raw(item: &Value, orig_items: &[OrigItem], used: &mut [bool]) -> String {
    if let Some(i) = orig_items
        .iter()
        .enumerate()
        .position(|(i, o)| !used[i] && o.value == *item)
    {
        used[i] = true;
        return orig_items[i].span.clone();
    }
    if let Value::Object(map) = item {
        for key_name in ["id", "key"] {
            let Some(identity) = map.get(key_name) else {
                continue;
            };
            if let Some(i) = orig_items
                .iter()
                .enumerate()
                .position(|(i, o)| !used[i] && o.value.get(key_name) == Some(identity))
            {
                used[i] = true;
                return merged_object_text(map, &orig_items[i]);
            }
        }
    }
    serde_json::to_string(item).unwrap_or_default()
}

fn merged_object_text(map: &Map<String, Value>, orig: &OrigItem) -> String {
    let mut parts: Vec<String> = Vec::with_capacity(map.len());
    for (key, value) in map.iter() {
        let unchanged = orig
            .fields
            .iter()
            .find(|f| &f.key == key && f.value == *value);
        match unchanged {
            Some(f) => parts.push(format!("{}:{}", f.key_span, f.value_span)),
            None => parts.push(format!(
                "{}:{}",
                serde_json::to_string(key).unwrap_or_default(),
                serde_json::to_string(value).unwrap_or_default()
            )),
        }
    }
    format!("{{{}}}", parts.join(","))
}

/// Byte scanner for JSON spans. Input is already validated by
/// `serde_json` in `JsonTable::from_text`, so failures here only
/// disable raw preservation; they never affect correctness of the
/// parsed values.
fn scan_ws(b: &[u8], mut i: usize) -> usize {
    while i < b.len() && matches!(b[i], b' ' | b'\t' | b'\n' | b'\r') {
        i += 1;
    }
    i
}

fn scan_string_end(b: &[u8], start: usize) -> Option<usize> {
    if b.get(start) != Some(&b'"') {
        return None;
    }
    let mut i = start + 1;
    while i < b.len() {
        match b[i] {
            b'\\' => i += 2,
            b'"' => return Some(i + 1),
            _ => i += 1,
        }
    }
    None
}

fn scan_value_end(b: &[u8], start: usize) -> Option<usize> {
    match *b.get(start)? {
        b'"' => scan_string_end(b, start),
        b'{' => {
            let mut i = scan_ws(b, start + 1);
            if b.get(i) == Some(&b'}') {
                return Some(i + 1);
            }
            loop {
                i = scan_ws(b, scan_string_end(b, i)?);
                if b.get(i) != Some(&b':') {
                    return None;
                }
                i = scan_ws(b, scan_value_end(b, scan_ws(b, i + 1))?);
                match b.get(i) {
                    Some(b',') => i = scan_ws(b, i + 1),
                    Some(b'}') => return Some(i + 1),
                    _ => return None,
                }
            }
        }
        b'[' => {
            let mut i = scan_ws(b, start + 1);
            if b.get(i) == Some(&b']') {
                return Some(i + 1);
            }
            loop {
                i = scan_ws(b, scan_value_end(b, i)?);
                match b.get(i) {
                    Some(b',') => i = scan_ws(b, i + 1),
                    Some(b']') => return Some(i + 1),
                    _ => return None,
                }
            }
        }
        _ => {
            let mut i = start;
            while i < b.len() && !matches!(b[i], b',' | b'}' | b']' | b' ' | b'\t' | b'\n' | b'\r')
            {
                i += 1;
            }
            (i > start).then_some(i)
        }
    }
}

/// Top-level fields of a JSON object text, in source order.
fn scan_object_fields(text: &str) -> Option<Vec<RawField>> {
    let b = text.as_bytes();
    let mut i = scan_ws(b, 0);
    if b.get(i) != Some(&b'{') {
        return None;
    }
    i = scan_ws(b, i + 1);
    let mut fields = Vec::new();
    if b.get(i) == Some(&b'}') {
        return Some(fields);
    }
    loop {
        let key_start = scan_ws(b, i);
        let key_end = scan_string_end(b, key_start)?;
        i = scan_ws(b, key_end);
        if b.get(i) != Some(&b':') {
            return None;
        }
        let value_start = scan_ws(b, i + 1);
        let value_end = scan_value_end(b, value_start)?;
        let key_span = &text[key_start..key_end];
        let value_span = &text[value_start..value_end];
        fields.push(RawField {
            key: serde_json::from_str(key_span).ok()?,
            key_span: key_span.to_owned(),
            value_span: value_span.to_owned(),
            value: serde_json::from_str(value_span).ok()?,
        });
        i = scan_ws(b, value_end);
        match b.get(i) {
            Some(b',') => i += 1,
            Some(b'}') => return Some(fields),
            _ => return None,
        }
    }
}

/// Element spans of the root `items` array, if present.
fn scan_items_spans(root_fields: &Option<Vec<RawField>>) -> Option<Vec<String>> {
    let items = root_fields.as_ref()?.iter().find(|f| f.key == "items")?;
    let text = &items.value_span;
    let b = text.as_bytes();
    let mut i = scan_ws(b, 0);
    if b.get(i) != Some(&b'[') {
        return None;
    }
    i = scan_ws(b, i + 1);
    let mut spans = Vec::new();
    if b.get(i) == Some(&b']') {
        return Some(spans);
    }
    loop {
        let start = scan_ws(b, i);
        let end = scan_value_end(b, start)?;
        spans.push(text[start..end].to_owned());
        i = scan_ws(b, end);
        match b.get(i) {
            Some(b',') => i += 1,
            Some(b']') => return Some(spans),
            _ => return None,
        }
    }
}

fn value_kind(v: &Value) -> &'static str {
    match v {
        Value::Null => "null",
        Value::Bool(_) => "bool",
        Value::Number(_) => "number",
        Value::String(_) => "string",
        Value::Array(_) => "array",
        Value::Object(_) => "object",
    }
}

/// `ExtractFirstTextAssetUtf8` (UnityFsHelper.cs:344-354): first
/// asset's data, BOM stripped, UTF-8 (lossy).
fn extract_first_text(bundle: &BundleData, path: &Path) -> Result<String, PipelineError> {
    let Some(asset) = bundle.assets.first() else {
        return Err(PipelineError::Metadata(format!(
            "No TextAsset found in: {}",
            path.display()
        )));
    };
    let bytes = asset
        .data
        .strip_prefix(&[0xEF, 0xBB, 0xBF])
        .unwrap_or(&asset.data);
    Ok(String::from_utf8_lossy(bytes).into_owned())
}

fn obj_str(v: &Value, key: &str) -> Option<String> {
    v.as_object()?.get(key)?.as_str().map(str::to_owned)
}

fn obj_i64(v: &Value, key: &str) -> Option<i64> {
    v.as_object()?.get(key)?.as_i64()
}

fn set_field(v: &mut Value, key: &str, value: Value) {
    if let Value::Object(map) = v {
        map.insert(key.to_owned(), value);
    }
}

fn upsert(items: &mut Vec<Value>, index: &mut HashMap<String, usize>, key: &str, value: Value) {
    if let Some(&idx) = index.get(key) {
        if idx < items.len() {
            items[idx] = value;
            return;
        }
    }
    index.insert(key.to_owned(), items.len());
    items.push(value);
}

fn build_index(items: &[Value], key_field: &str) -> HashMap<String, usize> {
    let mut map = HashMap::new();
    for (i, it) in items.iter().enumerate() {
        if let Some(k) = obj_str(it, key_field) {
            map.insert(k, i);
        }
    }
    map
}

/// Font-tag-only strip (`tja_to_switch.ps1:327` etc.):
/// `</?font(?:=[^>]*)?>`, case-insensitive, no trim.
fn strip_font_tags(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'<' {
            let mut j = i + 1;
            if j < bytes.len() && bytes[j] == b'/' {
                j += 1;
            }
            let name_end = j + 4.min(bytes.len() - j);
            if bytes.len() - j >= 4 && bytes[j..name_end].eq_ignore_ascii_case(b"font") {
                let after = &bytes[name_end..];
                if after.first() == Some(&b'>') {
                    i = name_end + 1;
                    continue;
                }
                if after.first() == Some(&b'=') {
                    if let Some(gt) = after.iter().position(|&b| b == b'>') {
                        i = name_end + gt + 1;
                        continue;
                    }
                }
            }
            out.push('<');
            i += 1;
        } else {
            // Copy one UTF-8 char.
            let ch_len = utf8_len(bytes[i]);
            let end = (i + ch_len).min(bytes.len());
            out.push_str(&text[i..end]);
            i = end;
        }
    }
    out
}

fn utf8_len(first: u8) -> usize {
    if first < 0x80 {
        1
    } else if first >> 5 == 0b110 {
        2
    } else if first >> 4 == 0b1110 {
        3
    } else {
        4
    }
}

/// `Resolve-FontType` (`tja_to_switch.ps1:136-140`).
fn resolve_font_type(text: &str, non_ascii_default: i64) -> i64 {
    if text.is_empty() {
        0
    } else if text.is_ascii() {
        3
    } else {
        non_ascii_default
    }
}

/// Title-screen credit text (`tja_to_switch.ps1:413`). The script
/// writes the literal `{0}` (never substituted); mirror it exactly so
/// `title_version_number` bytes and the `need_base_refresh`
/// comparison match PS-produced output.
fn credit_text(pack_name: &str, credit_name: &str) -> String {
    format!("Version : {{0}}\n{pack_name}\nBy {credit_name}")
}

/// `Convert-SteamFontType` (`tja_to_switch.ps1:174-183`).
fn convert_steam_font_type(st: i64) -> i64 {
    match st {
        0 => 0,
        1 => 3,
        2 => 1,
        3 => 4,
        4 => 2,
        _ => 0,
    }
}

fn decrypt_steam_file(path: &Path) -> Result<String, PipelineError> {
    let bytes = fs::read(path)?;
    let name = path
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    crate::steam::decrypt(&bytes, &name)
        .map_err(|e| PipelineError::Metadata(format!("{}: {e}", path.display())))
}

fn parse_items_array(text: &str, what: &str) -> Result<Vec<Value>, PipelineError> {
    let root: Value =
        serde_json::from_str(text).map_err(|e| PipelineError::Metadata(format!("{what}: {e}")))?;
    match root.get("items").cloned() {
        Some(Value::Array(arr)) => Ok(arr),
        _ => Err(PipelineError::Metadata(format!(
            "{what}: \"items\" is missing or not an array"
        ))),
    }
}

/// `Write-MetadataBundles` (`tja_to_switch.ps1:441-458`). Bundle names
/// are the in-game container paths, independent of the output paths.
fn write_metadata_bundles(
    target_dir: &Path,
    mi: &JsonTable,
    sd: &JsonTable,
    wd: &JsonTable,
    ip: &JsonTable,
    base: &BundleData,
) -> Result<(), PipelineError> {
    let specs: [(&str, &str, &str, &str, &JsonTable); 4] = [
        (
            "musicdata.unity3d",
            "assetbundlestreamingassets/readassets/musicdata.unity3d",
            "assets/assetbundlestreamingassets/readassets/musicdata.bytes",
            "musicdata",
            mi,
        ),
        (
            "songdata.unity3d",
            "assetbundlestreamingassets/readassets/songdata.unity3d",
            "assets/assetbundlestreamingassets/readassets/songdata.bytes",
            "songdata",
            sd,
        ),
        (
            "worddata.unity3d",
            "assetbundlestreamingassets/readassets/worddata.unity3d",
            "assets/assetbundlestreamingassets/readassets/worddata.bytes",
            "worddata",
            wd,
        ),
        (
            "initialpossessiondata.unity3d",
            "assetbundlestreamingassets/readassets/initialpossessiondata.unity3d",
            "assets/assetbundlestreamingassets/readassets/initialpossessiondata.bytes",
            "initialpossessiondata",
            ip,
        ),
    ];
    for (file, bundle_name, container_key, asset_name, table) in specs {
        let data = BundleData {
            bundle_name: bundle_name.to_owned(),
            unity_version: base.unity_version.clone(),
            target_platform: base.target_platform,
            type_blobs: base.type_blobs.clone(),
            assets: vec![BundleAsset {
                container_key: container_key.to_owned(),
                asset_name: asset_name.to_owned(),
                data: table.to_bytes(),
                path_id: 0,
            }],
        };
        write_bundle(&target_dir.join(file), &data)?;
    }
    Ok(())
}

fn copy_unmanaged_bundles(src: &Path, dst: &Path, reset: bool) -> Result<(), PipelineError> {
    let managed_lower: Vec<String> = MANAGED_BUNDLES.iter().map(|s| s.to_lowercase()).collect();
    let mut entries: Vec<PathBuf> = fs::read_dir(src)?
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .filter(|p| p.is_file())
        .collect();
    entries.sort();
    for path in entries {
        let Some(name) = path.file_name().map(|n| n.to_string_lossy().into_owned()) else {
            continue;
        };
        if !name.to_lowercase().ends_with(".unity3d")
            || managed_lower.contains(&name.to_lowercase())
        {
            continue;
        }
        let target = dst.join(&name);
        if reset || !target.exists() {
            fs::copy(&path, &target)?;
        }
    }
    Ok(())
}

fn norm_path_key(p: &Path) -> String {
    let abs = std::path::absolute(p).unwrap_or_else(|_| p.to_path_buf());
    abs.to_string_lossy()
        .trim_end_matches(['\\', '/'])
        .to_lowercase()
}

// ---------------------------------------------------------------------
// Slot scan
// ---------------------------------------------------------------------

fn parse_slot_number(name: &str) -> Option<u32> {
    let lower = name.to_lowercase();
    let digits = lower.strip_prefix("sdcache.")?;
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    digits.parse().ok()
}

fn is_presong_preview(name: &str) -> bool {
    // `PSONG_TJA*.acb` (case-insensitive on Windows).
    let lower = name.to_lowercase();
    lower.starts_with("psong_tja") && lower.ends_with(".acb")
}

struct SlotScan {
    used: BTreeMap<u32, u64>,
    existing_files: HashMap<String, PathBuf>,
    current_slot: u32,
}

fn scan_slots(
    cache_root: &Path,
    presong_dir: &Path,
    reset: bool,
    start_slot: u32,
    max_slot_mb: u64,
) -> Result<SlotScan, PipelineError> {
    if reset {
        let mut dirs: Vec<PathBuf> = fs::read_dir(cache_root)?
            .filter_map(|e| e.ok())
            .map(|e| e.path())
            .filter(|p| p.is_dir())
            .collect();
        dirs.sort();
        for dir in dirs {
            if let Some(name) = dir.file_name().map(|n| n.to_string_lossy().into_owned()) {
                if let Some(num) = parse_slot_number(&name) {
                    if num >= start_slot {
                        fs::remove_dir_all(&dir)?;
                    }
                }
            }
        }
        let mut previews: Vec<PathBuf> = fs::read_dir(presong_dir)?
            .filter_map(|e| e.ok())
            .map(|e| e.path())
            .filter(|p| p.is_file())
            .collect();
        previews.sort();
        for f in previews {
            if let Some(name) = f.file_name().map(|n| n.to_string_lossy().into_owned()) {
                if is_presong_preview(&name) {
                    fs::remove_file(&f)?;
                }
            }
        }
    }

    let mut used: BTreeMap<u32, u64> = BTreeMap::new();
    let mut existing_files: HashMap<String, PathBuf> = HashMap::new();
    let mut dirs: Vec<PathBuf> = fs::read_dir(cache_root)?
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .filter(|p| p.is_dir())
        .collect();
    dirs.sort();
    for dir in dirs {
        let Some(name) = dir.file_name().map(|n| n.to_string_lossy().into_owned()) else {
            continue;
        };
        let Some(num) = parse_slot_number(&name) else {
            continue;
        };
        let mut sum: u64 = 0;
        let mut files: Vec<PathBuf> = fs::read_dir(&dir)?
            .filter_map(|e| e.ok())
            .map(|e| e.path())
            .filter(|p| p.is_file())
            .collect();
        files.sort();
        for f in files {
            sum = sum.saturating_add(fs::metadata(&f)?.len());
            if let Some(fname) = f.file_name().map(|n| n.to_string_lossy().into_owned()) {
                existing_files.insert(fname, f);
            }
        }
        used.insert(num, sum);
    }

    let cap = max_slot_mb
        .checked_mul(1024 * 1024)
        .ok_or(SlotError::InvalidCap(max_slot_mb))?;
    let mut current_slot = start_slot;
    used.entry(current_slot).or_insert(0);
    while used.get(&current_slot).copied().unwrap_or(0) >= cap {
        current_slot += 1;
        if current_slot > 98 {
            return Err(SlotError::Overflow.into());
        }
        used.entry(current_slot).or_insert(0);
    }

    Ok(SlotScan {
        used,
        existing_files,
        current_slot,
    })
}

// ---------------------------------------------------------------------
// TJA discovery
// ---------------------------------------------------------------------

fn discover_tja_files(args: &Config) -> Result<Vec<PathBuf>, PipelineError> {
    let mut files: Vec<PathBuf> = Vec::new();
    if let Some(list) = opt_path(&args.tja_list_file) {
        if list.is_file() {
            let bytes = fs::read(list)?;
            let text = String::from_utf8_lossy(&bytes);
            for line in text.lines() {
                let trimmed = line.trim();
                if trimmed.is_empty() {
                    continue;
                }
                let p = PathBuf::from(trimmed);
                if p.is_file() {
                    files.push(p);
                }
            }
        }
    }
    if files.is_empty() && opt_path(&args.tja_list_file).is_none_or(|p| !p.is_file()) {
        collect_tja_recursive(&args.source_dir, &mut files);
        files.sort();
    }

    if !args.filter.is_empty() {
        let needle = args.filter.to_lowercase();
        files.retain(|p| p.to_string_lossy().to_lowercase().contains(&needle));
    }
    if args.limit > 0 {
        files.truncate(args.limit as usize);
    }
    Ok(files)
}

fn collect_tja_recursive(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let mut paths: Vec<PathBuf> = entries.filter_map(|e| e.ok().map(|e| e.path())).collect();
    paths.sort();
    for p in paths {
        if p.is_dir() {
            collect_tja_recursive(&p, out);
        } else if p
            .extension()
            .is_some_and(|e| e.to_string_lossy().eq_ignore_ascii_case("tja"))
            && !has_excluded_segment(&p)
        {
            out.push(p);
        }
    }
}

/// `[\\/]\.cache[\\/]` / `[\\/]ESE_clone[\\/]` on the full path.
fn has_excluded_segment(path: &Path) -> bool {
    path.components().any(|c| match c {
        Component::Normal(name) => {
            let s = name.to_string_lossy();
            s.eq_ignore_ascii_case(".cache") || s.eq_ignore_ascii_case("ESE_clone")
        }
        _ => false,
    })
}

// ---------------------------------------------------------------------
// Genre / exclusion helpers
// ---------------------------------------------------------------------

/// Directory part for `IsExcluded` (UnityFsHelper.cs:1021-1041):
/// source-relative directory when inside `source_dir`, else
/// grandparent-folder + "/" + parent-folder of the TJA path.
fn excluded_dir_part(source_dir: &Path, tja_path: &Path) -> String {
    if source_dir.is_dir() {
        if let Ok(rel) = tja_path.strip_prefix(source_dir) {
            if let Some(parent) = rel.parent() {
                return parent
                    .components()
                    .map(|c| c.as_os_str().to_string_lossy().into_owned())
                    .collect::<Vec<_>>()
                    .join("/");
            }
            return String::new();
        }
    }
    let song_dir = tja_path.parent().unwrap_or(Path::new(""));
    let p1 = song_dir
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    let p2 = song_dir
        .parent()
        .and_then(|d| d.file_name())
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    format!("{p2}/{p1}")
}

/// `ResolveGenreNo` candidates (UnityFsHelper.cs:1043-1075) with the
/// caller-loop trap: whitespace → skip, excluded token → -1 stop,
/// match → code.
fn resolve_genre(song_dir: &Path, tja_genre: &str) -> i32 {
    let parent_name = song_dir
        .parent()
        .and_then(|d| d.file_name())
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    let folder_name = song_dir
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    for raw in [&parent_name, &tja_genre.to_owned(), &folder_name] {
        if raw.trim().is_empty() {
            continue;
        }
        if is_excluded_candidate(raw) {
            return -1;
        }
        let no = genre_no(raw);
        if no >= 0 {
            return no;
        }
    }
    -1
}

/// TJA `GENRE:` header (the bridge's `pre_scan` does not carry genre;
/// `ConvertAll` reads it from parsed TJA metadata). First match before
/// `#START`/`COURSE:`, first 4096 bytes, same decoding as
/// `crate::tja::quick_titles`.
fn read_tja_genre(path: &Path) -> String {
    let Ok(mut file) = fs::File::open(path) else {
        return String::new();
    };
    let mut buf = Vec::new();
    if std::io::Read::by_ref(&mut file)
        .take(4096)
        .read_to_end(&mut buf)
        .is_err()
        || buf.is_empty()
    {
        return String::new();
    }
    let text: String = if buf.starts_with(&[0xEF, 0xBB, 0xBF]) {
        String::from_utf8_lossy(&buf[3..]).into_owned()
    } else {
        match std::str::from_utf8(&buf) {
            Ok(s) => s.to_owned(),
            Err(_) => encoding_rs::SHIFT_JIS.decode(&buf).0.into_owned(),
        }
    };
    for line in text.lines() {
        let t = line.trim();
        if starts_ci(t, "#START") || starts_ci(t, "COURSE:") {
            break;
        }
        if starts_ci(t, "GENRE:") {
            return t[6..].trim().to_owned();
        }
    }
    String::new()
}

fn starts_ci(s: &str, prefix: &str) -> bool {
    s.get(..prefix.len())
        .is_some_and(|p| p.eq_ignore_ascii_case(prefix))
}

// ---------------------------------------------------------------------
// Bridge client
// ---------------------------------------------------------------------

/// Max wait for one bridge response. Generous: one request converts at
/// most a batch of songs, which takes seconds, not minutes.
const BRIDGE_RESPONSE_TIMEOUT: Duration = Duration::from_secs(120);

struct BridgeClient {
    child: Child,
    stdin: Option<BufWriter<ChildStdin>>,
    /// Response lines from the reader thread (blocks in `read_line`
    /// there, so `request` can enforce `BRIDGE_RESPONSE_TIMEOUT`).
    lines: mpsc::Receiver<String>,
    next_id: u64,
}

impl BridgeClient {
    fn spawn(dll: &Path, game_root: Option<&Path>) -> Result<Self, PipelineError> {
        let mut cmd = bridge_command(dll);
        if let Some(gr) = game_root {
            cmd.arg("--game-root").arg(gr);
        }
        cmd.stdin(Stdio::piped()).stdout(Stdio::piped());
        let mut child = cmd.spawn().map_err(|e| {
            PipelineError::MissingBridge(format!(
                "failed to launch the .NET bridge (BRIDGE_DLL={}): {e}",
                dll.display()
            ))
        })?;
        let stdin = child.stdin.take().map(BufWriter::new);
        let stdout = child.stdout.take();
        let (Some(stdin), Some(stdout)) = (stdin, stdout) else {
            return Err(PipelineError::MissingBridge(format!(
                "failed to capture bridge stdio (BRIDGE_DLL={})",
                dll.display()
            )));
        };
        let (tx, lines) = mpsc::channel::<String>();
        std::thread::spawn(move || {
            let mut reader = BufReader::new(stdout);
            let mut line = String::new();
            loop {
                line.clear();
                match reader.read_line(&mut line) {
                    Ok(0) | Err(_) => break,
                    Ok(_) => {
                        if tx.send(line.clone()).is_err() {
                            break;
                        }
                    }
                }
            }
        });
        Ok(BridgeClient {
            child,
            stdin: Some(stdin),
            lines,
            next_id: 1,
        })
    }

    fn request(&mut self, mut req: Value) -> Result<Value, PipelineError> {
        let id = self.next_id;
        self.next_id += 1;
        if let Value::Object(map) = &mut req {
            map.insert("id".to_owned(), json!(id));
        }
        let mut line = serde_json::to_string(&req)
            .map_err(|e| PipelineError::Bridge(format!("serialize request: {e}")))?;
        line.push('\n');
        {
            let stdin = self
                .stdin
                .as_mut()
                .ok_or_else(|| PipelineError::Bridge("bridge stdin closed".to_owned()))?;
            stdin
                .write_all(line.as_bytes())
                .and_then(|_| stdin.flush())
                .map_err(|e| PipelineError::Bridge(format!("write to bridge: {e}")))?;
        }
        let resp_line = match self.lines.recv_timeout(BRIDGE_RESPONSE_TIMEOUT) {
            Ok(line) => line,
            Err(mpsc::RecvTimeoutError::Timeout) => {
                return Err(PipelineError::Bridge(format!(
                    "bridge did not answer request {id} within {}s",
                    BRIDGE_RESPONSE_TIMEOUT.as_secs()
                )));
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                return Err(PipelineError::Bridge(
                    "bridge closed the connection unexpectedly".to_owned(),
                ));
            }
        };
        let resp: Value = serde_json::from_str(&resp_line)
            .map_err(|e| PipelineError::Bridge(format!("invalid bridge response: {e}")))?;
        // A stray line on the bridge's stdout (game DLL noise that its
        // managed-console redirect cannot catch) must not be consumed
        // as this request's reply.
        let resp_id = resp.get("id").and_then(Value::as_u64);
        if resp_id != Some(id) {
            let text = resp.to_string();
            let preview: String = text.chars().take(200).collect();
            return Err(PipelineError::Bridge(format!(
                "bridge response id mismatch: expected {id}, got {preview}"
            )));
        }
        if resp.get("ok") != Some(&Value::Bool(true)) {
            let msg = resp
                .get("error")
                .and_then(Value::as_str)
                .map(str::to_owned)
                .unwrap_or_else(|| resp.to_string());
            return Err(PipelineError::Bridge(msg));
        }
        Ok(resp)
    }

    fn shutdown(mut self) {
        if let Some(mut stdin) = self.stdin.take() {
            let id = self.next_id;
            let _ = writeln!(stdin, "{{\"id\":{id},\"op\":\"end\"}}");
            let _ = stdin.flush();
            drop(stdin);
        }
        // Bounded wait: a bridge that ignores `end` must not hang exit.
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            match self.child.try_wait() {
                Ok(Some(_)) => break,
                Ok(None) if Instant::now() < deadline => {
                    std::thread::sleep(Duration::from_millis(50));
                }
                _ => {
                    let _ = self.child.kill();
                    let _ = self.child.wait();
                    break;
                }
            }
        }
    }
}

// ---------------------------------------------------------------------
// Work items / pre-scan parsing
// ---------------------------------------------------------------------

#[derive(Debug, Clone, Default)]
struct Titles {
    t_default: String,
    t_en: String,
    t_tw: String,
    t_cn: String,
    t_ko: String,
    s_default: String,
    s_en: String,
    s_tw: String,
    s_cn: String,
    s_ko: String,
}

#[derive(Debug)]
struct WorkItem {
    tja_path: PathBuf,
    song_dir: PathBuf,
    base_name: String,
    wave_path: PathBuf,
    song_id: String,
    song_file_name: String,
    preview_file_name: String,
    unique_id: u32,
    bundle_file_name: String,
    song_delay: i64,
    demo_start: f64,
    genre: String,
    titles: Titles,
    stars: [i32; 5],
    shinuchi: [i32; 5],
    branches: [bool; 5],
    skip_preview_audio: bool,
    skip2p_fumen: bool,
    skip_practice_csv: bool,
}

#[derive(Debug)]
struct PreScanItem {
    path: String,
    error: Option<String>,
    file_hash: u32,
    wave: String,
    song_delay: i64,
    demo_start: f64,
    titles: Titles,
    stars: [i32; 5],
    shinuchi: [i32; 5],
    branches: [bool; 5],
}

fn prescan_string(v: &Value, key: &str) -> String {
    v.get(key).and_then(Value::as_str).unwrap_or("").to_owned()
}

fn parse_prescan_item(v: &Value) -> PreScanItem {
    let arr5_i64 = |key: &str| -> [i32; 5] {
        let mut out = [0i32; 5];
        if let Some(arr) = v.get(key).and_then(Value::as_array) {
            for (i, x) in arr.iter().take(5).enumerate() {
                out[i] = x.as_i64().unwrap_or(0) as i32;
            }
        }
        out
    };
    let arr5_bool = |key: &str| -> [bool; 5] {
        let mut out = [false; 5];
        if let Some(arr) = v.get(key).and_then(Value::as_array) {
            for (i, x) in arr.iter().take(5).enumerate() {
                out[i] = x.as_bool().unwrap_or(false);
            }
        }
        out
    };
    PreScanItem {
        path: prescan_string(v, "path"),
        error: v.get("error").and_then(Value::as_str).map(str::to_owned),
        file_hash: v.get("file_hash").and_then(Value::as_u64).unwrap_or(0) as u32,
        wave: prescan_string(v, "wave"),
        song_delay: v.get("song_delay").and_then(Value::as_i64).unwrap_or(0),
        demo_start: v.get("demo_start").and_then(Value::as_f64).unwrap_or(0.0),
        titles: Titles {
            t_default: prescan_string(v, "title_ja"),
            t_en: prescan_string(v, "title_en"),
            t_tw: prescan_string(v, "title_tw"),
            t_cn: prescan_string(v, "title_cn"),
            t_ko: prescan_string(v, "title_ko"),
            s_default: prescan_string(v, "subtitle_ja"),
            s_en: prescan_string(v, "subtitle_en"),
            s_tw: prescan_string(v, "subtitle_tw"),
            s_cn: prescan_string(v, "subtitle_cn"),
            s_ko: prescan_string(v, "subtitle_ko"),
        },
        stars: arr5_i64("stars"),
        shinuchi: arr5_i64("shinuchi_scores"),
        branches: arr5_bool("branches"),
    }
}

fn b64_decode(s: &str) -> Result<Vec<u8>, PipelineError> {
    fn val(c: u8) -> Result<u32, PipelineError> {
        match c {
            b'A'..=b'Z' => Ok((c - b'A') as u32),
            b'a'..=b'z' => Ok((c - b'a' + 26) as u32),
            b'0'..=b'9' => Ok((c - b'0' + 52) as u32),
            b'+' => Ok(62),
            b'/' => Ok(63),
            _ => Err(PipelineError::Bridge(
                "invalid base64 in bridge response".to_owned(),
            )),
        }
    }
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len() * 3 / 4 + 3);
    let (chunks, remainder) = bytes.as_chunks::<4>();
    for chunk in chunks {
        let pad = chunk.iter().filter(|&&c| c == b'=').count();
        if pad > 2 {
            return Err(PipelineError::Bridge(
                "invalid base64 padding in bridge response".to_owned(),
            ));
        }
        let mut acc: u32 = 0;
        for (i, &c) in chunk.iter().enumerate() {
            let v = if c == b'=' { 0 } else { val(c)? };
            if c == b'=' && i < 2 {
                return Err(PipelineError::Bridge(
                    "invalid base64 padding in bridge response".to_owned(),
                ));
            }
            acc = (acc << 6) | v;
        }
        out.push((acc >> 16) as u8);
        if pad < 2 {
            out.push((acc >> 8) as u8);
        }
        if pad < 1 {
            out.push(acc as u8);
        }
    }
    if !remainder.is_empty() {
        return Err(PipelineError::Bridge(
            "truncated base64 in bridge response".to_owned(),
        ));
    }
    Ok(out)
}

/// Bundle layout from a bridge `convert_song` success item, mirroring
/// `ParallelSongConverter.ConvertAll` (UnityFsHelper.cs:1213-1288):
/// per-difficulty fumen with fallback (m,h,n,e,x), optional 2P copies,
/// practice CSV (bytes+csv), song ACB; preview ACB written to presong.
fn build_song_bundle(
    wk: &WorkItem,
    res: &Value,
    base: &BundleData,
    presong_dir: &Path,
    tmp_bundle_path: &Path,
) -> Result<u64, PipelineError> {
    let fail = |msg: String| {
        PipelineError::Bridge(format!(
            "Failed to convert '{}': {msg}",
            wk.tja_path.display()
        ))
    };

    let fumen_obj = res
        .get("fumen")
        .and_then(Value::as_object)
        .ok_or_else(|| fail("missing \"fumen\" in bridge response".to_owned()))?;
    let mut fumen: HashMap<String, Vec<u8>> = HashMap::new();
    for (suffix, encoded) in fumen_obj {
        if let Some(text) = encoded.as_str() {
            fumen.insert(suffix.clone(), b64_decode(text)?);
        }
    }
    let fallback = ["m", "h", "n", "e", "x"]
        .iter()
        .find_map(|s| fumen.get(*s))
        .ok_or_else(|| fail("no supported difficulty in bridge response".to_owned()))?
        .clone();

    let p2_suffixes: &[&str] = if wk.skip2p_fumen {
        &[""]
    } else {
        &["", "_1", "_2"]
    };
    let mut assets: Vec<BundleAsset> = Vec::new();
    let push_fumen = |req: &str, assets: &mut Vec<BundleAsset>| {
        let bytes: &[u8] = fumen.get(req).map(Vec::as_slice).unwrap_or(&fallback);
        for p2 in p2_suffixes {
            let a_name = format!("{}_{req}{p2}", wk.song_id);
            assets.push(BundleAsset {
                container_key: format!("assets/assetbundleassets/fumen/{}/{}", wk.song_id, a_name)
                    + ".bytes",
                asset_name: a_name,
                data: bytes.to_vec(),
                path_id: 0,
            });
        }
    };
    for req in ["e", "n", "h", "m"] {
        push_fumen(req, &mut assets);
    }
    if fumen.contains_key("x") {
        push_fumen("x", &mut assets);
    }

    if !wk.skip_practice_csv {
        let csv_text = res
            .get("csv_base64")
            .and_then(Value::as_str)
            .ok_or_else(|| fail("missing \"csv_base64\" in bridge response".to_owned()))?;
        let csv = b64_decode(csv_text)?;
        for ext in ["bytes", "csv"] {
            assets.push(BundleAsset {
                container_key: format!("assets/assetbundleassets/csv/{}.{ext}", wk.song_id),
                asset_name: wk.song_id.clone(),
                data: csv.clone(),
                path_id: 0,
            });
        }
    }

    let acb_text = res
        .get("acb_base64")
        .and_then(Value::as_str)
        .ok_or_else(|| fail("missing \"acb_base64\" in bridge response".to_owned()))?;
    assets.push(BundleAsset {
        container_key: format!(
            "assets/assetbundleassets/sound/song/song_{}_acb.bytes",
            wk.song_id
        ),
        asset_name: format!("{}_acb", wk.song_file_name),
        data: b64_decode(acb_text)?,
        path_id: 0,
    });

    if !wk.skip_preview_audio {
        let preview_text = res
            .get("preview_acb_base64")
            .and_then(Value::as_str)
            .ok_or_else(|| fail("missing \"preview_acb_base64\" in bridge response".to_owned()))?;
        let preview_bytes = b64_decode(preview_text)?;
        fs::write(
            presong_dir.join(format!("{}.acb", wk.preview_file_name)),
            preview_bytes,
        )?;
    }

    let data = BundleData {
        bundle_name: format!("{}.unity3d", wk.bundle_file_name),
        unity_version: base.unity_version.clone(),
        target_platform: base.target_platform,
        type_blobs: base.type_blobs.clone(),
        assets,
    };
    write_bundle(tmp_bundle_path, &data)?;
    Ok(fs::metadata(tmp_bundle_path)?.len())
}

#[derive(Debug)]
struct ConvertedSong {
    wk_index: usize,
    genre_no: i32,
    bundle_size: u64,
    tmp_bundle_path: PathBuf,
}

fn fmt_mb(bytes: u64) -> String {
    let mb = bytes as f64 / (1024.0 * 1024.0);
    let rounded = (mb * 100.0).round() / 100.0;
    if rounded == rounded.trunc() {
        format!("{}", rounded as i64)
    } else {
        let text = format!("{rounded:.2}");
        text.trim_end_matches('0').trim_end_matches('.').to_owned()
    }
}

// ---------------------------------------------------------------------
// Pipeline
// ---------------------------------------------------------------------

fn is_cancelled(args: &Config) -> bool {
    args.cancel
        .as_ref()
        .map(|c| c.load(Ordering::Relaxed))
        .unwrap_or(false)
}

pub fn run(
    args: &Config,
    tx: &std::sync::mpsc::Sender<PipelineEvent>,
) -> Result<Summary, PipelineError> {
    let timer = Instant::now();

    // --- validation (tja_to_switch.ps1:44-46; TitleId is new) ---
    if args.title_id.len() != 16 || !args.title_id.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err(PipelineError::InvalidTitleId(args.title_id.clone()));
    }
    if !(1..=98).contains(&args.start_cache_slot) {
        return Err(PipelineError::InvalidStartCacheSlot(args.start_cache_slot));
    }
    // Bridge availability is checked before any filesystem work so a
    // missing BRIDGE_DLL fails fast with a clear error (smoke test).
    let bridge_dll = bridge_dll_path()?;

    let skip_preview_audio = args.skip_preview_audio || args.fast_mode;
    let max_parallel = if args.max_parallel == 0 {
        let cores = std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(1);
        cores.clamp(1, 12) as u32
    } else {
        args.max_parallel
    };

    if !args.source_dir.is_dir() {
        return Err(PipelineError::SourceDirNotFound(args.source_dir.clone()));
    }
    let exe = exe_dir();
    let output_dir = opt_path(&args.output_dir)
        .map(Path::to_path_buf)
        .unwrap_or_else(|| exe.join("switch_output"));
    let base_read_assets = resolve_base_read_assets(
        opt_path(&args.base_read_assets_dir),
        &exe,
        args.game_version,
        tx,
    )?;
    let game_root = discover_game_root();
    let steam_read_assets = game_root
        .join("Taiko no Tatsujin Rhythm Festival_Data")
        .join("StreamingAssets")
        .join("ReadAssets");

    pln!(
        tx,
        "=== {} Converter (Standalone Parallel Cache Mode / x{max_parallel}) - By {} ===",
        args.pack_name,
        args.credit_name
    );
    pln!(tx, "Source TJA Dir     : {}", args.source_dir.display());
    pln!(tx, "Base ReadAssets Dir: {}", base_read_assets.display());
    pln!(tx, "Output Root Dir    : {}", output_dir.display());
    pln!(tx, "Title ID           : {}", args.title_id);
    pln!(tx, "Game Version       : {}", args.game_version);
    pln!(
        tx,
        "Cache Slots        : SDCache.{:04}.. (Max {} MB/slot)",
        args.start_cache_slot,
        args.max_slot_mb
    );

    // --- output layout (tja_to_switch.ps1:186-204) ---
    let romfs_sa = output_dir
        .join("atmosphere")
        .join("contents")
        .join(&args.title_id)
        .join("romfs")
        .join("Data")
        .join("StreamingAssets");
    let out_read_assets = romfs_sa
        .join("assetbundlestreamingassets")
        .join("readassets");
    let presong_dir = romfs_sa.join("Sound").join("presong");
    let cache_root = output_dir.join("Cache Data");
    for dir in [&out_read_assets, &presong_dir, &cache_root] {
        fs::create_dir_all(dir)?;
    }
    copy_unmanaged_bundles(&base_read_assets, &out_read_assets, args.reset)?;

    let use_existing_out = !args.reset
        && MANAGED_BUNDLES
            .iter()
            .all(|f| out_read_assets.join(f).is_file());
    let load_dir = if use_existing_out {
        out_read_assets.clone()
    } else {
        base_read_assets.clone()
    };
    pln!(
        tx,
        "Loading metadata bundles from: {} ({})",
        load_dir.display(),
        if use_existing_out {
            "incremental"
        } else {
            "base"
        }
    );

    let (mut mi, base_music) = JsonTable::load(&load_dir.join("musicdata.unity3d"))?;
    let (mut sd, _) = JsonTable::load(&load_dir.join("songdata.unity3d"))?;
    let (mut wd, _) = JsonTable::load(&load_dir.join("worddata.unity3d"))?;
    let (mut ip, _) = JsonTable::load(&load_dir.join("initialpossessiondata.unity3d"))?;

    // --- standalone strip (tja_to_switch.ps1:232-285) ---
    if !args.keep_external_songs {
        let mut removed_ids: HashSet<String> = HashSet::new();
        let mut removed_uids: HashSet<i64> = HashSet::new();
        for s in &sd.items {
            let Some(sid) = obj_str(s, "id") else {
                continue;
            };
            if obj_str(s, "HasInPackage").as_deref() == Some("2")
                && !sid.to_lowercase().starts_with("tja")
            {
                if let Some(uid) = obj_i64(s, "uniqueId") {
                    removed_uids.insert(uid);
                }
                removed_ids.insert(sid);
            }
        }
        if !removed_ids.is_empty() {
            mi.items
                .retain(|it| obj_str(it, "id").is_none_or(|id| !removed_ids.contains(&id)));
            sd.items
                .retain(|it| obj_str(it, "id").is_none_or(|id| !removed_ids.contains(&id)));
            wd.items.retain(|it| {
                let Some(key) = obj_str(it, "key") else {
                    return true;
                };
                let Some(rest) = key.strip_prefix("song_") else {
                    return true;
                };
                let captured = rest
                    .strip_prefix("sub_")
                    .or_else(|| rest.strip_prefix("detail_"))
                    .unwrap_or(rest);
                !removed_ids.contains(captured)
            });
            ip.items.retain(|it| {
                !(obj_i64(it, "Type") == Some(4)
                    && obj_i64(it, "Id").is_some_and(|id| removed_uids.contains(&id)))
            });
        }
        pln!(
            tx,
            "Standalone mode: stripped {} external cache song(s), kept {} base song(s).",
            removed_ids.len(),
            mi.items.len()
        );
    }

    let mut used_unique_ids: HashSet<u32> = HashSet::new();
    let mut mi_id_to_idx: HashMap<String, usize> = HashMap::new();
    for (i, it) in mi.items.iter().enumerate() {
        if let Some(uid) = obj_i64(it, "uniqueId").and_then(|v| u32::try_from(v).ok()) {
            used_unique_ids.insert(uid);
        }
        if let Some(id) = obj_str(it, "id") {
            mi_id_to_idx.insert(id, i);
        }
    }
    let mut sd_id_to_idx = build_index(&sd.items, "id");
    let mut wd_key_to_idx = build_index(&wd.items, "key");

    let had_search_keys = wd_key_to_idx.contains_key("category_search")
        && wd_key_to_idx.contains_key("search_panel_input");

    // --- Steam UI merge (tja_to_switch.ps1:312-352) ---
    if !had_search_keys {
        let word_path = steam_read_assets.join("newwordlist.bin");
        if word_path.is_file() {
            match decrypt_steam_file(&word_path)
                .and_then(|text| parse_items_array(&text, "Steam newwordlist.bin"))
            {
                Ok(steam_items) => {
                    let mut added = 0usize;
                    for sw in &steam_items {
                        let Some(key) = obj_str(sw, "key") else {
                            continue;
                        };
                        if key.is_empty()
                            || key.starts_with("song_")
                            || wd_key_to_idx.contains_key(&key)
                        {
                            continue;
                        }
                        let font3 = |txt: &str| strip_font_tags(txt);
                        let mut obj = Map::new();
                        let ja = font3(&obj_str(sw, "jpText").unwrap_or_default());
                        let en = font3(&obj_str(sw, "enText").unwrap_or_default());
                        let fr = font3(&obj_str(sw, "frText").unwrap_or_default());
                        let it = font3(&obj_str(sw, "itText").unwrap_or_default());
                        let de = font3(&obj_str(sw, "deText").unwrap_or_default());
                        let es = font3(&obj_str(sw, "esText").unwrap_or_default());
                        let tw = font3(&obj_str(sw, "tcText").unwrap_or_default());
                        let cn = font3(&obj_str(sw, "scText").unwrap_or_default());
                        let ko = font3(&obj_str(sw, "krText").unwrap_or_default());
                        obj.insert("key".to_owned(), Value::String(key.clone()));
                        obj.insert("japaneseText".to_owned(), Value::String(ja));
                        obj.insert("englishUsText".to_owned(), Value::String(en));
                        obj.insert(
                            "englishUsFontType".to_owned(),
                            json!(convert_steam_font_type(
                                obj_i64(sw, "enFontType").unwrap_or(0)
                            )),
                        );
                        obj.insert("frenchText".to_owned(), Value::String(fr));
                        obj.insert(
                            "frenchFontType".to_owned(),
                            json!(convert_steam_font_type(
                                obj_i64(sw, "frFontType").unwrap_or(0)
                            )),
                        );
                        obj.insert("italianText".to_owned(), Value::String(it));
                        obj.insert(
                            "italianFontType".to_owned(),
                            json!(convert_steam_font_type(
                                obj_i64(sw, "itFontType").unwrap_or(0)
                            )),
                        );
                        obj.insert("germanText".to_owned(), Value::String(de));
                        obj.insert(
                            "germanFontType".to_owned(),
                            json!(convert_steam_font_type(
                                obj_i64(sw, "deFontType").unwrap_or(0)
                            )),
                        );
                        obj.insert("spanishText".to_owned(), Value::String(es));
                        obj.insert(
                            "spanishFontType".to_owned(),
                            json!(convert_steam_font_type(
                                obj_i64(sw, "esFontType").unwrap_or(0)
                            )),
                        );
                        obj.insert("chineseTText".to_owned(), Value::String(tw));
                        obj.insert(
                            "chineseTFontType".to_owned(),
                            json!(convert_steam_font_type(
                                obj_i64(sw, "tcFontType").unwrap_or(0)
                            )),
                        );
                        obj.insert("chineseSText".to_owned(), Value::String(cn));
                        obj.insert(
                            "chineseSFontType".to_owned(),
                            json!(convert_steam_font_type(
                                obj_i64(sw, "scFontType").unwrap_or(0)
                            )),
                        );
                        obj.insert("koreanText".to_owned(), Value::String(ko));
                        obj.insert(
                            "koreanFontType".to_owned(),
                            json!(convert_steam_font_type(
                                obj_i64(sw, "krFontType").unwrap_or(0)
                            )),
                        );
                        wd_key_to_idx.insert(key, wd.items.len());
                        wd.items.push(Value::Object(obj));
                        added += 1;
                    }
                    let _ = tx.send(PipelineEvent::Log(format!(
                        "Merged {added} missing UI word entries from Steam ReadAssets (search UI enabled)."
                    )));
                }
                Err(e) => {
                    pln!(
                        tx,
                        "Warning: Failed to merge Steam newwordlist.bin UI keys: {e}"
                    );
                }
            }
        }
    }

    // --- Steam KeyWord map (tja_to_switch.ps1:354-369, silent) ---
    let mut steam_kw: HashMap<String, String> = HashMap::new();
    let mi_path = steam_read_assets.join("musicinfo.bin");
    if mi_path.is_file() {
        if let Ok(text) = decrypt_steam_file(&mi_path) {
            if let Ok(items) = parse_items_array(&text, "Steam musicinfo.bin") {
                for sm in &items {
                    if let (Some(id), Some(kw)) = (obj_str(sm, "Id"), obj_str(sm, "KeyWord")) {
                        if !kw.trim().is_empty() {
                            steam_kw.insert(id, kw);
                        }
                    }
                }
            }
        }
    }

    // --- strip legacy keyWord + populate songdata KeyWord (371-408) ---
    let mut need_schema_refresh = false;
    for item in mi.items.iter_mut() {
        if let Value::Object(map) = item {
            if map.shift_remove("keyWord").is_some() {
                need_schema_refresh = true;
            }
        }
    }
    for s in sd.items.iter_mut() {
        let kw_missing = s.as_object().is_none_or(|m| !m.contains_key("KeyWord"));
        let kw_blank = obj_str(s, "KeyWord").is_none_or(|k| k.trim().is_empty());
        if kw_missing || kw_blank {
            if kw_missing {
                need_schema_refresh = true;
            }
            let sid = obj_str(s, "id").unwrap_or_default();
            if let Some(kw) = steam_kw.get(&sid) {
                set_field(s, "KeyWord", Value::String(kw.clone()));
                need_schema_refresh = true;
            } else if wd_key_to_idx.contains_key(&format!("song_{sid}")) {
                let mut parts: Vec<String> = Vec::new();
                for wk in [format!("song_{sid}"), format!("song_sub_{sid}")] {
                    if let Some(&idx) = wd_key_to_idx.get(&wk) {
                        if let Some(w) = wd.items.get(idx) {
                            for fld in ["japaneseText", "englishUsText"] {
                                let fv = obj_str(w, fld).unwrap_or_default();
                                if !fv.trim().is_empty() && !parts.contains(&fv) {
                                    parts.push(fv);
                                }
                            }
                        }
                    }
                }
                set_field(s, "KeyWord", Value::String(parts.join(",")));
            } else {
                set_field(s, "KeyWord", Value::String(String::new()));
            }
        }
    }

    // --- title screen credit (tja_to_switch.ps1:410-435) ---
    let mut need_base_refresh = !had_search_keys || need_schema_refresh;
    if let Some(&idx) = wd_key_to_idx.get("title_version_number") {
        let credit = credit_text(&args.pack_name, &args.credit_name);
        let cred = &mut wd.items[idx];
        if obj_str(cred, "japaneseText").as_deref() != Some(&credit) {
            need_base_refresh = true;
        }
        let specs: [(&str, Option<&str>, i64); 9] = [
            ("japaneseText", None, 0),
            ("englishUsText", Some("englishUsFontType"), 3),
            ("frenchText", Some("frenchFontType"), 3),
            ("italianText", Some("italianFontType"), 3),
            ("germanText", Some("germanFontType"), 3),
            ("spanishText", Some("spanishFontType"), 3),
            ("chineseTText", Some("chineseTFontType"), 1),
            ("chineseSText", Some("chineseSFontType"), 4),
            ("koreanText", Some("koreanFontType"), 2),
        ];
        for (text_key, font_key, non_ascii) in specs {
            set_field(cred, text_key, Value::String(credit.clone()));
            if let Some(fk) = font_key {
                let ft = resolve_font_type(&credit, non_ascii);
                set_field(cred, fk, json!(ft));
            }
        }
    }

    // --- cache clean standalone base (tja_to_switch.ps1:460-479) ---
    let custom_base = exe.join(args.game_version.base_dir_name());
    if !use_existing_out
        && !args.keep_external_songs
        && (need_base_refresh || !custom_base.join("musicdata.unity3d").is_file())
    {
        let cache_result = (|| -> Result<(), PipelineError> {
            fs::create_dir_all(&custom_base)?;
            if norm_path_key(&base_read_assets) != norm_path_key(&custom_base) {
                copy_unmanaged_bundles(&base_read_assets, &custom_base, true)?;
            }
            write_metadata_bundles(&custom_base, &mi, &sd, &wd, &ip, &base_music)
        })();
        match cache_result {
            Ok(()) => pln!(
                tx,
                "Saved clean standalone base readassets to: {}",
                custom_base.display()
            ),
            Err(e) => pln!(
                tx,
                "Warning: Failed to cache standalone base readassets: {e}"
            ),
        }
    }

    let mut possessed: HashSet<i64> = HashSet::new();
    for it in &ip.items {
        if obj_i64(it, "Type") == Some(4) {
            if let Some(id) = obj_i64(it, "Id") {
                possessed.insert(id);
            }
        }
    }

    // --- leftover font cleanup + existing titles (489-516) ---
    if use_existing_out {
        let lang_props = [
            "japaneseText",
            "englishUsText",
            "frenchText",
            "italianText",
            "germanText",
            "spanishText",
            "chineseTText",
            "chineseSText",
            "koreanText",
        ];
        for item in wd.items.iter_mut() {
            let Some(key) = obj_str(item, "key") else {
                continue;
            };
            let lower = key.to_lowercase();
            if lower.starts_with("song_tja") || lower.starts_with("song_sub_tja") {
                for prop in lang_props {
                    if let Some(raw) = obj_str(item, prop) {
                        let cleaned = strip_rich_tags(&raw);
                        if cleaned != raw {
                            set_field(item, prop, Value::String(cleaned));
                        }
                    }
                }
            }
        }
    }
    let mut existing_titles: HashSet<String> = HashSet::new();
    for it in &mi.items {
        let Some(sid) = obj_str(it, "id") else {
            continue;
        };
        if let Some(&idx) = wd_key_to_idx.get(&format!("song_{sid}")) {
            if let Some(w) = wd.items.get(idx) {
                for fld in ["japaneseText", "englishUsText"] {
                    let n = normalize_title(&obj_str(w, fld).unwrap_or_default());
                    if !n.is_empty() {
                        existing_titles.insert(n);
                    }
                }
            }
        }
    }

    // --- slot scan (518-552) ---
    let mut scan = scan_slots(
        &cache_root,
        &presong_dir,
        args.reset,
        args.start_cache_slot,
        args.max_slot_mb,
    )?;

    // --- discovery (554-575) ---
    let tja_files = discover_tja_files(args)?;
    let total_count = tja_files.len();
    pln!(
        tx,
        "Found {total_count} TJA file(s) to convert (Parallelism: x{max_parallel})."
    );
    let mut progress = Progress::new(total_count, Some(tx.clone()));

    let mut converted_count = 0usize;
    let mut skipped_existing = 0usize;
    let mut duplicate_count = 0usize;
    let mut excluded_count = 0usize;

    // --- Phase 1+2 through the bridge (583-730) ---
    let tmp_work_root = cache_root.join(format!("_work_{}", std::process::id()));
    let game_root_arg = if game_root.join("BepInEx").is_dir() {
        Some(game_root.clone())
    } else {
        None
    };
    let mut bridge: Option<BridgeClient> = None;
    let mut work_items: Vec<WorkItem> = Vec::new();
    let mut converted_songs: Vec<ConvertedSong> = Vec::new();
    let mut phase_error: Option<PipelineError> = None;

    if !tja_files.is_empty() {
        match BridgeClient::spawn(&bridge_dll, game_root_arg.as_deref()) {
            Ok(client) => bridge = Some(client),
            Err(e) => phase_error = Some(e),
        }
    }

    if phase_error.is_none() {
        if let Some(client) = bridge.as_mut() {
            // Pre-scan in chunks (bridge parallelizes internally).
            let mut pre_items: Vec<PreScanItem> = Vec::with_capacity(total_count);
            for chunk in tja_files.chunks(512) {
                if is_cancelled(args) {
                    phase_error = Some(PipelineError::Cancelled);
                    break;
                }
                let paths: Vec<Value> = chunk.iter().map(|p| json!(p.to_string_lossy())).collect();
                match client.request(json!({
                    "op": "pre_scan",
                    "paths": paths,
                    "max_parallel": max_parallel,
                })) {
                    Ok(resp) => {
                        let items = resp
                            .get("items")
                            .and_then(Value::as_array)
                            .cloned()
                            .unwrap_or_default();
                        if items.len() != chunk.len() {
                            phase_error = Some(PipelineError::Bridge(format!(
                                "pre_scan returned {} items for {} requested",
                                items.len(),
                                chunk.len()
                            )));
                            break;
                        }
                        pre_items.extend(items.iter().map(parse_prescan_item));
                    }
                    Err(e) => {
                        phase_error = Some(e);
                        break;
                    }
                }
            }

            if phase_error.is_none() {
                // Sequential filter/dedup/UniqueId assignment in
                // pre-scan order (tja_to_switch.ps1:589-719).
                let mut next_uid = args.start_unique_id;
                for pre in &pre_items {
                    let tja_path = PathBuf::from(&pre.path);
                    let song_dir = tja_path.parent().map(Path::to_path_buf).unwrap_or_default();
                    let base_name = tja_path
                        .file_stem()
                        .map(|s| s.to_string_lossy().into_owned())
                        .unwrap_or_default();

                    if !args.include_non_standard
                        && is_excluded(&excluded_dir_part(&args.source_dir, &tja_path), "")
                    {
                        pln!(tx, "[Exclude] '{base_name}' (special mode / dojo / tower)");
                        excluded_count += 1;
                        progress.inc();
                        continue;
                    }
                    if let Some(err) = &pre.error {
                        pln!(
                            tx,
                            "Warning: Failed during pre-check '{}': {err}",
                            tja_path.display()
                        );
                        progress.inc();
                        continue;
                    }

                    let song_id = song_id(pre.file_hash);
                    let song_upper = song_id.to_uppercase();
                    let song_file_name = format!("SONG_{song_upper}");
                    let preview_file_name = format!("PSONG_{song_upper}");

                    if !args.force && !args.reset {
                        if let Some(&idx) = mi_id_to_idx.get(&song_id) {
                            if let Some(exist_uid) = obj_i64(&mi.items[idx], "uniqueId")
                                .and_then(|v| u32::try_from(v).ok())
                            {
                                let exist_bundle = format!("{exist_uid:04}_swtaiko_001");
                                let preview_ok = skip_preview_audio
                                    || presong_dir
                                        .join(format!("{preview_file_name}.acb"))
                                        .is_file();
                                if scan.existing_files.contains_key(&exist_bundle) && preview_ok {
                                    let _ = tx.send(PipelineEvent::Log(format!(
                                        "[Skip] '{base_name}' ({song_id} / uid={exist_uid}) is already converted."
                                    )));
                                    skipped_existing += 1;
                                    progress.inc();
                                    continue;
                                }
                            }
                        }
                    }

                    let norm_ja = normalize_title(&pre.titles.t_default);
                    let norm_en = normalize_title(&pre.titles.t_en);
                    if !args.allow_duplicates
                        && ((!norm_ja.is_empty() && existing_titles.contains(&norm_ja))
                            || (!norm_en.is_empty() && existing_titles.contains(&norm_en)))
                    {
                        pln!(
                            tx,
                            "[Skip Duplicate] '{base_name}' (title='{}')",
                            pre.titles.t_default
                        );
                        duplicate_count += 1;
                        progress.inc();
                        continue;
                    }

                    // NOTE: the script's alt-wave fallback
                    // (Get-ChildItem -Include "*.ogg",...) never
                    // matches in pwsh without a trailing `\*`
                    // (verified: returns nothing), so a missing
                    // declared wave always skips. Mirrored here.
                    let wave_path = song_dir.join(&pre.wave);
                    if !wave_path.is_file() {
                        pln!(
                            tx,
                            "Warning: Skipping '{}' (audio file '{}' not found)",
                            tja_path.file_name().unwrap_or_default().to_string_lossy(),
                            pre.wave
                        );
                        progress.inc();
                        continue;
                    }

                    if !norm_ja.is_empty() {
                        existing_titles.insert(norm_ja);
                    }
                    if !norm_en.is_empty() {
                        existing_titles.insert(norm_en);
                    }

                    let uid = if let Some(&idx) = mi_id_to_idx.get(&song_id) {
                        match obj_i64(&mi.items[idx], "uniqueId")
                            .and_then(|v| u32::try_from(v).ok())
                        {
                            Some(u) => u,
                            None => {
                                let _ = tx.send(PipelineEvent::Log(format!(
                                    "Warning: Failed during pre-check '{}': existing entry for {song_id} has no valid uniqueId",
                                    tja_path.display()
                                )));
                                progress.inc();
                                continue;
                            }
                        }
                    } else {
                        let mut found: Option<u32> = None;
                        let mut c = next_uid;
                        loop {
                            if c > args.max_unique_id {
                                break;
                            }
                            if !used_unique_ids.contains(&c) {
                                found = Some(c);
                                break;
                            }
                            match c.checked_add(1) {
                                Some(n) => c = n,
                                None => break,
                            }
                        }
                        if found.is_none() {
                            let mut c = 0u32;
                            while c < args.start_unique_id {
                                if !used_unique_ids.contains(&c) {
                                    found = Some(c);
                                    break;
                                }
                                c += 1;
                            }
                        }
                        match found {
                            Some(u) => {
                                next_uid = u;
                                used_unique_ids.insert(u);
                                u
                            }
                            None => {
                                let _ = tx.send(PipelineEvent::Log(format!(
                                    "Warning: Failed during pre-check '{}': No free UniqueId slots remaining (max={}). Increase -MaxUniqueId.",
                                    tja_path.display(),
                                    args.max_unique_id
                                )));
                                progress.inc();
                                continue;
                            }
                        }
                    };

                    work_items.push(WorkItem {
                        tja_path: tja_path.clone(),
                        song_dir: song_dir.clone(),
                        base_name,
                        wave_path,
                        song_id,
                        song_file_name,
                        preview_file_name,
                        unique_id: uid,
                        bundle_file_name: format!("{uid:04}_swtaiko_001"),
                        song_delay: pre.song_delay,
                        demo_start: pre.demo_start,
                        genre: read_tja_genre(&tja_path),
                        titles: pre.titles.clone(),
                        stars: pre.stars,
                        shinuchi: pre.shinuchi,
                        branches: pre.branches,
                        skip_preview_audio,
                        skip2p_fumen: args.skip2p_fumen,
                        skip_practice_csv: args.skip_practice_csv,
                    });
                }

                // Phase 2: bridge conversion in chunks.
                if !work_items.is_empty() {
                    if let Err(e) = fs::create_dir_all(&tmp_work_root) {
                        phase_error = Some(e.into());
                    }
                }
                let mut wk_idx = 0usize;
                while phase_error.is_none() && wk_idx < work_items.len() {
                    if is_cancelled(args) {
                        phase_error = Some(PipelineError::Cancelled);
                        break;
                    }
                    let end = (wk_idx + 16).min(work_items.len());
                    let chunk = &work_items[wk_idx..end];
                    let items: Vec<Value> = chunk
                        .iter()
                        .map(|wk| {
                            json!({
                                "tja_path": wk.tja_path.to_string_lossy(),
                                "wave_path": wk.wave_path.to_string_lossy(),
                                "song_id": wk.song_id,
                                "song_file_name": wk.song_file_name,
                                "preview_file_name": wk.preview_file_name,
                                "song_delay": wk.song_delay,
                                "demo_start": wk.demo_start,
                                "skip_preview_audio": wk.skip_preview_audio,
                                "skip_practice_csv": wk.skip_practice_csv,
                            })
                        })
                        .collect();
                    let resp = match client.request(json!({
                        "op": "convert_song",
                        "work_dir": tmp_work_root.to_string_lossy(),
                        "max_parallel": max_parallel,
                        "items": items,
                    })) {
                        Ok(r) => r,
                        Err(e) => {
                            phase_error = Some(e);
                            break;
                        }
                    };
                    let Some(results) = resp.get("items").and_then(Value::as_array) else {
                        phase_error = Some(PipelineError::Bridge(
                            "convert_song response has no \"items\" array".to_owned(),
                        ));
                        break;
                    };
                    if results.len() != chunk.len() {
                        phase_error = Some(PipelineError::Bridge(format!(
                            "convert_song returned {} items for {} requested",
                            results.len(),
                            chunk.len()
                        )));
                        break;
                    }
                    for (offset, res) in results.iter().enumerate() {
                        let idx = wk_idx + offset;
                        // Reborrow chunk item through work_items to
                        // satisfy the borrow checker across pushes.
                        let ok = res.get("ok") == Some(&Value::Bool(true));
                        let excluded = res.get("excluded") == Some(&Value::Bool(true));
                        let err_msg = res
                            .get("error_message")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .to_owned();
                        if ok {
                            let (genre_no, is_excl) = {
                                let wk = &work_items[idx];
                                let dir_part = excluded_dir_part(&args.source_dir, &wk.tja_path);
                                let full_excl = is_excluded(&dir_part, &wk.genre);
                                let gn = resolve_genre(&wk.song_dir, &wk.genre);
                                (gn, full_excl)
                            };
                            if !args.include_non_standard && (is_excl || genre_no < 0) {
                                let wk = &work_items[idx];
                                pln!(
                                    tx,
                                    "[Exclude] '{}' (unsupported or unknown genre: '{}')",
                                    wk.base_name,
                                    wk.genre
                                );
                                excluded_count += 1;
                                progress.inc();
                                continue;
                            }
                            let genre_no = if genre_no < 0 { 0 } else { genre_no };
                            let tmp_bundle_path = cache_root
                                .join(format!("_tmp_{}", work_items[idx].bundle_file_name));
                            let build = {
                                let wk = &work_items[idx];
                                build_song_bundle(
                                    wk,
                                    res,
                                    &base_music,
                                    &presong_dir,
                                    &tmp_bundle_path,
                                )
                            };
                            match build {
                                Ok(bundle_size) => {
                                    let wk = &work_items[idx];
                                    pln!(
                                        tx,
                                        "[{}/{}] Converted '{}' -> {} (uid={}, {})",
                                        progress.next_cur(),
                                        total_count,
                                        wk.base_name,
                                        wk.song_id,
                                        wk.unique_id,
                                        wk.bundle_file_name
                                    );
                                    converted_songs.push(ConvertedSong {
                                        wk_index: idx,
                                        genre_no,
                                        bundle_size,
                                        tmp_bundle_path,
                                    });
                                }
                                Err(e) => {
                                    // ConvertAll reports per-song failures
                                    // on stdout (UnityFsHelper.cs:1315).
                                    pln!(
                                        tx,
                                        "Failed to convert '{}': {e}",
                                        work_items[idx].tja_path.display()
                                    );
                                }
                            }
                            progress.inc();
                        } else if excluded {
                            if !err_msg.is_empty() {
                                pln!(tx, "{err_msg}");
                            }
                            excluded_count += 1;
                            progress.inc();
                        } else {
                            if !err_msg.is_empty() {
                                pln!(tx, "{err_msg}");
                            }
                            progress.inc();
                        }
                    }
                    wk_idx = end;
                }
            }
        }
    }

    if let Some(client) = bridge.take() {
        client.shutdown();
    }
    let _ = fs::remove_dir_all(&tmp_work_root);
    if let Some(e) = phase_error {
        return Err(e);
    }

    // --- Phase 3: slot assignment + metadata edits (732-887) ---
    converted_songs.sort_by_key(|cs| work_items[cs.wk_index].unique_id);
    for cs in &converted_songs {
        let wk = &work_items[cs.wk_index];
        let bundle_size = cs.bundle_size;

        if let Some(old_path) = scan.existing_files.remove(&wk.bundle_file_name) {
            let old_size = fs::metadata(&old_path).map(|m| m.len()).unwrap_or(0);
            if let Some(slot) = old_path
                .parent()
                .and_then(|d| d.file_name())
                .and_then(|n| parse_slot_number(&n.to_string_lossy()))
            {
                if let Some(used) = scan.used.get_mut(&slot) {
                    *used = used.saturating_sub(old_size);
                }
            }
            fs::remove_file(&old_path)?;
        }

        let snapshot: Vec<(u32, u64)> = scan.used.iter().map(|(k, v)| (*k, *v)).collect();
        let assigned = match allocate_with_initial_used(
            &[bundle_size],
            args.max_slot_mb,
            scan.current_slot,
            &snapshot,
        ) {
            Ok(slots) => slots,
            Err(e) => {
                let _ = fs::remove_file(&cs.tmp_bundle_path);
                return Err(e.into());
            }
        };
        let slot = assigned[0];
        scan.current_slot = slot;

        let slot_dir = cache_root.join(format!("SDCache.{slot:04}"));
        fs::create_dir_all(&slot_dir)?;
        let final_path = slot_dir.join(&wk.bundle_file_name);
        if fs::rename(&cs.tmp_bundle_path, &final_path).is_err() {
            fs::copy(&cs.tmp_bundle_path, &final_path)?;
            let _ = fs::remove_file(&cs.tmp_bundle_path);
        }
        *scan.used.entry(slot).or_insert(0) += bundle_size;
        scan.existing_files
            .insert(wk.bundle_file_name.clone(), final_path);

        let s = wk.stars;
        let sh = wk.shinuchi;
        let br = wk.branches;
        let star_e = if s[0] > 0 { s[0] } else { s[3] };
        let star_n = if s[1] > 0 { s[1] } else { s[3] };
        let star_h = if s[2] > 0 { s[2] } else { s[3] };
        let star_m = if s[3] > 0 { s[3] } else { 5 };
        let shin_e = if sh[0] > 0 { sh[0] } else { sh[3] };
        let shin_n = if sh[1] > 0 { sh[1] } else { sh[3] };
        let shin_h = if sh[2] > 0 { sh[2] } else { sh[3] };
        let shin_m = if sh[3] > 0 { sh[3] } else { 1000 };
        let shin_x = if sh[4] > 0 { sh[4] } else { 1000 };

        let uid = wk.unique_id;
        let mut mi_entry = Map::new();
        let put = |m: &mut Map<String, Value>, k: &str, v: Value| {
            m.insert(k.to_owned(), v);
        };
        put(&mut mi_entry, "uniqueId", json!(uid));
        put(&mut mi_entry, "id", json!(wk.song_id));
        put(&mut mi_entry, "songFileName", json!(wk.song_file_name));
        put(&mut mi_entry, "order", json!(900_000u64 + uid as u64));
        put(&mut mi_entry, "genreNo", json!(cs.genre_no));
        put(&mut mi_entry, "debug", json!(false));
        put(&mut mi_entry, "branchEasy", json!(br[0]));
        put(&mut mi_entry, "branchNormal", json!(br[1]));
        put(&mut mi_entry, "branchHard", json!(br[2]));
        put(&mut mi_entry, "branchMania", json!(br[3]));
        put(&mut mi_entry, "branchUra", json!(br[4]));
        put(&mut mi_entry, "starEasy", json!(star_e));
        put(&mut mi_entry, "starNormal", json!(star_n));
        put(&mut mi_entry, "starHard", json!(star_h));
        put(&mut mi_entry, "starMania", json!(star_m));
        put(&mut mi_entry, "starUra", json!(s[4]));
        put(&mut mi_entry, "shinutiEasy", json!(shin_e));
        put(&mut mi_entry, "shinutiNormal", json!(shin_n));
        put(&mut mi_entry, "shinutiHard", json!(shin_h));
        put(&mut mi_entry, "shinutiMania", json!(shin_m));
        put(&mut mi_entry, "shinutiUra", json!(shin_x));
        put(&mut mi_entry, "shinutiEasyDuet", json!(shin_e));
        put(&mut mi_entry, "shinutiNormalDuet", json!(shin_n));
        put(&mut mi_entry, "shinutiHardDuet", json!(shin_h));
        put(&mut mi_entry, "shinutiManiaDuet", json!(shin_m));
        put(&mut mi_entry, "shinutiUraDuet", json!(shin_x));
        upsert(
            &mut mi.items,
            &mut mi_id_to_idx,
            &wk.song_id,
            Value::Object(mi_entry),
        );

        let mut kw_parts: Vec<String> = Vec::new();
        for part in [
            &wk.titles.t_default,
            &wk.titles.t_en,
            &wk.titles.s_default,
            &wk.base_name,
        ] {
            if !part.trim().is_empty() && !kw_parts.iter().any(|p| p == part) {
                kw_parts.push(part.clone());
            }
        }
        let mut sd_entry = Map::new();
        put(&mut sd_entry, "uniqueId", json!(uid));
        put(&mut sd_entry, "id", json!(wk.song_id));
        put(&mut sd_entry, "isLock", json!(false));
        put(&mut sd_entry, "exclusionSongSelect", json!(false));
        put(&mut sd_entry, "session", json!(false));
        put(&mut sd_entry, "isOnlineUsed", json!(false));
        put(&mut sd_entry, "DLC", json!(args.dlc_key));
        put(&mut sd_entry, "isRecording", json!(true));
        put(&mut sd_entry, "isNew", json!(false));
        put(&mut sd_entry, "HasInPackage", json!("2"));
        put(
            &mut sd_entry,
            "HasPreviewInPackage",
            json!(!wk.skip_preview_audio),
        );
        put(&mut sd_entry, "Reserve1", json!(""));
        put(&mut sd_entry, "Reserve2", json!(""));
        put(&mut sd_entry, "Reserve3", json!(""));
        put(&mut sd_entry, "previewPos", json!(0));
        put(&mut sd_entry, "fumenOffsetPos", json!(0));
        put(&mut sd_entry, "playable_region_list", json!("1,2,3"));
        put(&mut sd_entry, "subscription_region_list", json!("1,2,3"));
        put(&mut sd_entry, "dlc_region_list", json!("1,2,3"));
        put(&mut sd_entry, "calorie_e", json!(0));
        put(&mut sd_entry, "calorie_n", json!(0));
        put(
            &mut sd_entry,
            "calorie_e_1furi",
            json!(0.0277083333333333f64),
        );
        put(
            &mut sd_entry,
            "calorie_n_1furi",
            json!(0.0277083333333333f64),
        );
        put(&mut sd_entry, "dancerSet", json!(""));
        put(&mut sd_entry, "KeyWord", json!(kw_parts.join(",")));
        upsert(
            &mut sd.items,
            &mut sd_id_to_idx,
            &wk.song_id,
            Value::Object(sd_entry),
        );

        let t = &wk.titles;
        let word_specs: [(&str, &str, &str, &str, &str, &str); 3] = [
            (
                &format!("song_{}", wk.song_id),
                &t.t_default,
                &t.t_en,
                &t.t_tw,
                &t.t_cn,
                &t.t_ko,
            ),
            (
                &format!("song_sub_{}", wk.song_id),
                &t.s_default,
                &t.s_en,
                &t.s_tw,
                &t.s_cn,
                &t.s_ko,
            ),
            (
                &format!("song_detail_{}", wk.song_id),
                "",
                &t.t_default,
                &t.t_default,
                &t.t_default,
                &t.t_default,
            ),
        ];
        for (key, ja, en, tw, cn, ko) in word_specs {
            let mut wd_obj = Map::new();
            put(&mut wd_obj, "key", json!(key));
            put(&mut wd_obj, "japaneseText", json!(ja));
            put(&mut wd_obj, "englishUsText", json!(en));
            put(
                &mut wd_obj,
                "englishUsFontType",
                json!(resolve_font_type(en, 3)),
            );
            put(&mut wd_obj, "frenchText", json!(en));
            put(
                &mut wd_obj,
                "frenchFontType",
                json!(resolve_font_type(en, 3)),
            );
            put(&mut wd_obj, "italianText", json!(en));
            put(
                &mut wd_obj,
                "italianFontType",
                json!(resolve_font_type(en, 3)),
            );
            put(&mut wd_obj, "germanText", json!(en));
            put(
                &mut wd_obj,
                "germanFontType",
                json!(resolve_font_type(en, 3)),
            );
            put(&mut wd_obj, "spanishText", json!(en));
            put(
                &mut wd_obj,
                "spanishFontType",
                json!(resolve_font_type(en, 3)),
            );
            put(&mut wd_obj, "chineseTText", json!(tw));
            put(
                &mut wd_obj,
                "chineseTFontType",
                json!(resolve_font_type(tw, 1)),
            );
            put(&mut wd_obj, "chineseSText", json!(cn));
            put(
                &mut wd_obj,
                "chineseSFontType",
                json!(resolve_font_type(cn, 4)),
            );
            put(&mut wd_obj, "koreanText", json!(ko));
            put(
                &mut wd_obj,
                "koreanFontType",
                json!(resolve_font_type(ko, 2)),
            );
            upsert(
                &mut wd.items,
                &mut wd_key_to_idx,
                key,
                Value::Object(wd_obj),
            );
        }

        if !possessed.contains(&(uid as i64)) {
            possessed.insert(uid as i64);
            let mut ip_obj = Map::new();
            put(&mut ip_obj, "Type", json!(4));
            put(&mut ip_obj, "Id", json!(uid));
            put(&mut ip_obj, "Value", json!(1));
            ip.items.push(Value::Object(ip_obj));
        }

        converted_count += 1;
    }

    // --- write metadata bundles (889-891) ---
    pln!(
        tx,
        "Packing ReadAssets UnityFS bundles in parallel ({} total songs)...",
        mi.items.len()
    );
    write_metadata_bundles(&out_read_assets, &mi, &sd, &wd, &ip, &base_music)?;

    // --- summary (893-905) ---
    let elapsed = timer.elapsed().as_secs_f64();
    // PowerShell rounds to 2dp then prints the shortest form ("12.5").
    let elapsed_text = {
        let rounded = (elapsed * 100.0).round() / 100.0;
        if rounded == rounded.trunc() {
            format!("{}", rounded as i64)
        } else {
            format!("{rounded:.2}")
                .trim_end_matches('0')
                .trim_end_matches('.')
                .to_owned()
        }
    };
    pln!(
        tx,
        "Done in {elapsed_text}s (x{max_parallel})! Newly converted: {converted_count}, \
         Skipped(existing): {skipped_existing}, Skipped(duplicate): {duplicate_count}, \
         Excluded(genre/dojo): {excluded_count}"
    );
    pln!(
        tx,
        "  RomFS  : {}\\atmosphere\\contents\\{}",
        output_dir.display(),
        args.title_id
    );
    pln!(tx, "  Caches :");
    let mut summary_slots: Vec<u32> = Vec::new();
    for (slot_num, bytes) in &scan.used {
        let s_dir = cache_root.join(format!("SDCache.{slot_num:04}"));
        if s_dir.is_dir() {
            let cnt = fs::read_dir(&s_dir)
                .map(|rd| {
                    rd.filter(|e| e.as_ref().is_ok_and(|e| e.path().is_file()))
                        .count()
                })
                .unwrap_or(0);
            pln!(
                tx,
                "    SDCache.{slot_num:04} : {cnt} file(s), {} MB",
                fmt_mb(*bytes)
            );
            summary_slots.push(*slot_num);
        }
    }

    // --- SD sync (907-914) ---
    if let Some(sd_root) = opt_path(&args.sync_to_sd) {
        let sd_root_text = sd_root.as_os_str().to_string_lossy();
        let sd_root_buf = if sd_root_text.len() == 2
            && sd_root_text.ends_with(':')
            && sd_root_text
                .chars()
                .next()
                .is_some_and(|c| c.is_ascii_alphabetic())
        {
            PathBuf::from(format!("{sd_root_text}\\"))
        } else {
            sd_root.to_path_buf()
        };
        let src_atmo = output_dir
            .join("atmosphere")
            .join("contents")
            .join(&args.title_id);
        let sd_atmo = sd_root_buf
            .join("atmosphere")
            .join("contents")
            .join(&args.title_id);
        pln!(
            tx,
            "Syncing atmosphere RomFS to Switch SD ({}) via robocopy /MT:16...",
            sd_atmo.display()
        );
        let status = Command::new("robocopy")
            .arg(&src_atmo)
            .arg(&sd_atmo)
            .args(["/E", "/XO", "/MT:16", "/NFL", "/NDL", "/NJH"])
            .status()?;
        let _ = status; // robocopy exit codes 0-7 are success-ish; PowerShell script ignores it.
        let _ = tx.send(PipelineEvent::Log(
            "SD Sync completed! (Note: Import Cache Data\\SDCache.XXXX via JKSV or DBI MTP Responder.)"
                .to_string(),
        ));
    }

    Ok(Summary {
        converted: converted_count,
        skipped: skipped_existing + duplicate_count,
        slots: summary_slots,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn json_table_roundtrip_preserves_raw_tokens() {
        // Float token + \u00A0 escape must survive untouched, in both
        // an unchanged item and a field-merged (mutated) item; this
        // is the byte-parity behavior the PowerShell JsonNode has.
        let text = concat!(
            r#"{"items":[{"id":"tja1","score":0.027708333333333329,"note":"x"},{"id":"tja2","note":"a"#,
            "\\u00A0",
            r#"b"}],"version":1}"#
        );
        let mut table = JsonTable::from_text(text).unwrap();
        table.items[0]["note"] = json!("changed");
        let out = String::from_utf8(table.to_bytes()).unwrap();
        assert!(
            out.contains("0.027708333333333329"),
            "float token rewritten: {out}"
        );
        assert!(
            out.contains(&format!("\"a{}b\"", "\\u00A0")),
            "escape rewritten: {out}"
        );
        assert!(out.contains(r#""changed""#), "mutation lost: {out}");
        assert!(out.contains(r#""version":1"#), "root field lost: {out}");
        // Untouched table is byte-identical to the input.
        let fresh = JsonTable::from_text(text).unwrap();
        assert_eq!(String::from_utf8(fresh.to_bytes()).unwrap(), text);
    }

    #[test]
    fn sibling_bridge_prefers_exe_over_dll() {
        let dir = Path::new("tool");
        assert_eq!(
            sibling_bridge_candidates(dir),
            [dir.join("Bridge.exe"), dir.join("Bridge.dll")]
        );
    }

    #[test]
    fn json_table_removed_and_added_items() {
        let text = r#"{"items":[{"id":"tja1","v":1},{"id":"tja2","v":2}]}"#;
        let mut table = JsonTable::from_text(text).unwrap();
        table.items.retain(|it| it["id"] != "tja1");
        table.items.push(json!({"id": "tja3", "v": 3}));
        let out = String::from_utf8(table.to_bytes()).unwrap();
        assert_eq!(
            out,
            r#"{"items":[{"id":"tja2","v":2},{"id":"tja3","v":3}]}"#
        );
    }

    #[test]
    fn base64_roundtrip_cases() {
        assert_eq!(b64_decode("").unwrap(), Vec::<u8>::new());
        assert_eq!(b64_decode("QQ==").unwrap(), b"A");
        assert_eq!(b64_decode("QUI=").unwrap(), b"AB");
        assert_eq!(b64_decode("QUJD").unwrap(), b"ABC");
        assert_eq!(b64_decode("aGVsbG8=").unwrap(), b"hello");
        assert!(b64_decode("!!!").is_err());
        assert!(b64_decode("QQ").is_err());
        assert!(b64_decode("=QQ=").is_err());
    }

    #[test]
    fn font_tag_strip_cases() {
        assert_eq!(strip_font_tags("<font=#fff>Hi</font>"), "Hi");
        assert_eq!(strip_font_tags("<FONT>Hi</FONT>"), "Hi");
        assert_eq!(
            strip_font_tags("<color=#fff>Hi</color>"),
            "<color=#fff>Hi</color>"
        );
        assert_eq!(strip_font_tags("<fonts>"), "<fonts>");
        assert_eq!(strip_font_tags("題<あ>"), "題<あ>");
    }

    #[test]
    fn fmt_mb_cases() {
        assert_eq!(fmt_mb(0), "0");
        assert_eq!(fmt_mb(1024 * 1024), "1");
        assert_eq!(fmt_mb(1536 * 1024), "1.5");
        assert_eq!(fmt_mb(12_345_678), "11.77");
    }

    #[test]
    fn presong_preview_pattern() {
        assert!(is_presong_preview("PSONG_TJA1234ABCD.acb"));
        assert!(is_presong_preview("psong_tjafoo.ACB"));
        assert!(!is_presong_preview("PSONG_123.acb"));
        assert!(!is_presong_preview("PSONG_TJA1234.txt"));
    }

    #[test]
    fn slot_number_parse() {
        assert_eq!(parse_slot_number("SDCache.0007"), Some(7));
        assert_eq!(parse_slot_number("sdcache.42"), Some(42));
        assert_eq!(parse_slot_number("SDCache."), None);
        assert_eq!(parse_slot_number("SDCache.x1"), None);
        assert_eq!(parse_slot_number("_work_123"), None);
    }

    #[test]
    fn credit_text_mirrors_ps_literal() {
        // tja_to_switch.ps1:413 writes the literal "{0}" (never
        // substituted in the script): "Version : {0}`n$PackName`nBy
        // $CreditName". Pin the exact bytes, including "{0}".
        assert_eq!(
            credit_text("shimix", "shimi"),
            "Version : {0}\nshimix\nBy shimi"
        );
        assert_eq!(credit_text("mypack", "me"), "Version : {0}\nmypack\nBy me");
    }

    #[test]
    fn convert_steam_font_type_all_arms() {
        // tja_to_switch.ps1:174-183, including 4 => 2 and default => 0.
        assert_eq!(convert_steam_font_type(0), 0);
        assert_eq!(convert_steam_font_type(1), 3);
        assert_eq!(convert_steam_font_type(2), 1);
        assert_eq!(convert_steam_font_type(3), 4);
        assert_eq!(convert_steam_font_type(4), 2);
        assert_eq!(convert_steam_font_type(5), 0);
        assert_eq!(convert_steam_font_type(-1), 0);
    }

    #[test]
    fn game_root_env_precedence() {
        use std::collections::HashSet;
        // exe at `walk/a/b/c/d/e`; the walk starts at its parent
        // `walk/a/b/c/d` and checks 4 levels up.
        let exe = PathBuf::from("walk/a/b/c/d/e");
        let env_game = PathBuf::from("envgame");
        let walk_game = PathBuf::from("walk/a/b");

        let pick = |existing: &[PathBuf], env: Option<&Path>| {
            let set: HashSet<PathBuf> = existing.iter().cloned().collect();
            resolve_game_root(env, &exe, &|p: &Path| set.contains(p))
        };

        // Valid env wins over a valid walk result.
        assert_eq!(
            pick(&[env_game.clone(), walk_game.clone()], Some(&env_game)),
            env_game
        );
        // Unset env: walk result.
        assert_eq!(pick(&[walk_game.clone()], None), walk_game);
        // Marker-less env falls through to a successful walk.
        let markerless = PathBuf::from("elsewhere");
        assert_eq!(pick(&[walk_game.clone()], Some(&markerless)), walk_game);
        // Marker-less env beats a failed walk (explicit setting).
        assert_eq!(pick(&[], Some(&markerless)), markerless);
        // Empty env is treated as unset.
        assert_eq!(pick(&[walk_game.clone()], Some(Path::new(""))), walk_game);
        // Neither env nor walk matched: walk result as before
        // (4 unchecked levels up from `walk/a/b/c/d` is `walk`).
        assert_eq!(pick(&[], None), PathBuf::from("walk"));
    }

    #[test]
    fn genre_resolution_trap() {
        // ["08 pop", "J-POP"] must be -1: excluded stop beats later match.
        let dir = Path::new("root").join("08 pop").join("song");
        assert_eq!(resolve_genre(&dir, "J-POP"), -1);
        let dir2 = Path::new("root").join("J-POP").join("song");
        assert_eq!(resolve_genre(&dir2, ""), 0);
    }
}

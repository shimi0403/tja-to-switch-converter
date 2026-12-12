//! egui application ported from the WinForms layout of
//! `tja_to_switch_gui.ps1` (layout lines 111-472).
//!
//! The GUI persists no settings (the WinForms GUI keeps only
//! in-memory fields plus the `%TEMP%\tja_switch_selected.txt`
//! selection file passed to the CLI via `-TjaListFile`). Conversion
//! runs the `tja-to-switch` CLI binary as a child process; stdout
//! `PROGRESS:cur/total` lines drive the progress bar and everything
//! else goes to the on-screen log (stderr lines prefixed `[ERR] `,
//! as in the PowerShell `AsyncProcessRunner`). Log lines are always
//! English: CLI output is English and GUI-side lines go through
//! [`crate::i18n::log_tr`].

use std::collections::{BTreeMap, HashMap, HashSet};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::time::Duration;

use eframe::egui::{self, Color32, RichText};
use serde_json::Value;

use crate::i18n::{self, Lang};
use crate::paths;

const TID_KEYS: [&str; 3] = ["TidJp", "TidUsEu", "TidAsia"];
const MAX_LOG_LINES: usize = 10_000;

#[derive(Debug, Clone)]
pub struct SongEntry {
    pub title: String,
    pub name: String,
    pub genre: String,
    pub top_genre: String,
    pub path: PathBuf,
    pub excluded: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Status {
    Idle,
    Starting,
    Progress(u32, u32),
    Done(i32),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum GenreTri {
    Unchecked,
    Checked,
    Indeterminate,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Field {
    Source,
    Base,
    Output,
    SdSync,
}

#[derive(Debug, Clone)]
struct Modal {
    title: String,
    message: String,
}

enum ChildMsg {
    Out(String),
    Err(String),
    OutEof,
    ErrEof,
}

struct ChildHandle {
    child: Child,
    rx: Receiver<ChildMsg>,
    out_eof: bool,
    err_eof: bool,
    exit_code: Option<i32>,
}

/// Theme preference chosen in the UI; `System` follows the OS.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ThemePref {
    System,
    Light,
    Dark,
}

impl ThemePref {
    fn effective_dark(self, system_dark: bool) -> bool {
        match self {
            ThemePref::System => system_dark,
            ThemePref::Light => false,
            ThemePref::Dark => true,
        }
    }

    fn key(self) -> &'static str {
        match self {
            ThemePref::System => "ThemeSystem",
            ThemePref::Light => "ThemeLight",
            ThemePref::Dark => "ThemeDark",
        }
    }
}

pub struct UIState {
    pub source: String,
    pub base: String,
    pub output: String,
    pub sd_sync: String,
    pub search: String,
    pub songs: Vec<SongEntry>,
    pub checked: HashSet<PathBuf>,
    pub lang: Lang,
    pub theme_pref: ThemePref,
    /// Effective dark mode currently applied (for themed widget colors).
    dark_effective: bool,
    pub skip_preview: bool,
    pub force: bool,
    pub reset: bool,
    pub start_slot: u32,
    pub max_slot_mb: u64,
    pub start_uid: u32,
    pub max_uid: u32,
    pub parallel: u32,
    pub skip_duplicates: bool,
    pub exclude_non_std: bool,
    pub title_id_text: String,
    pub title_id_preset: Option<usize>,
    pub game_version_preset: usize,
    pub log_lines: Vec<String>,
    /// Joined log text cache, keyed by `log_version`. Rebuilding one
    /// label per line every frame (up to 10k clones + layouts at
    /// 10fps while converting) was a visible flicker source.
    log_version: u64,
    log_cache: (u64, String),
    status: Status,
    progress_cur: u32,
    progress_tot: u32,
    child: Option<ChildHandle>,
    modal: Option<Modal>,
    test_mode: bool,
    test_mode_done: bool,
}

fn exe_dir() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(Path::to_path_buf))
        .unwrap_or_else(|| PathBuf::from("."))
}

/// Env pairs for the CLI child from a resolved bridge candidate:
/// `BRIDGE_DLL` always, `GAME_ROOT` when the candidate carries a
/// derived game-root hint. Pure over the injected resolution
/// result, so tests need no filesystem or process env.
fn cli_bridge_env(candidate: Option<&paths::BridgeCandidate>) -> Vec<(&'static str, PathBuf)> {
    let Some(candidate) = candidate else {
        return Vec::new();
    };
    let mut out = vec![("BRIDGE_DLL", candidate.path.clone())];
    if let Some(game_root) = &candidate.game_root {
        out.push(("GAME_ROOT", game_root.clone()));
    }
    out
}

fn default_parallel() -> u32 {
    let cores = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(1);
    cores.clamp(1, 12) as u32
}

impl UIState {
    pub fn new(lang: Lang, exe_dir: &Path, test_mode: bool) -> UIState {
        let defaults = paths::defaults(exe_dir);
        UIState {
            source: defaults.source.display().to_string(),
            base: defaults.base.display().to_string(),
            output: defaults.output.display().to_string(),
            sd_sync: String::new(),
            search: String::new(),
            songs: Vec::new(),
            checked: HashSet::new(),
            lang,
            theme_pref: ThemePref::System,
            dark_effective: false,
            skip_preview: false,
            force: false,
            reset: false,
            start_slot: 1,
            max_slot_mb: 3800,
            start_uid: 0,
            max_uid: 9999,
            parallel: default_parallel(),
            skip_duplicates: true,
            exclude_non_std: true,
            title_id_text: i18n::tr(lang, TID_KEYS[0]).to_owned(),
            title_id_preset: Some(0),
            game_version_preset: 0,
            log_lines: Vec::new(),
            log_version: 0,
            log_cache: (0, String::new()),
            status: Status::Idle,
            progress_cur: 0,
            progress_tot: 0,
            child: None,
            modal: None,
            test_mode,
            test_mode_done: false,
        }
    }

    fn tr<'a>(&self, key: &'a str) -> &'a str {
        i18n::tr(self.lang, key)
    }

    fn log(&mut self, line: String) {
        self.log_lines.push(line);
        if self.log_lines.len() > MAX_LOG_LINES {
            let excess = self.log_lines.len() - MAX_LOG_LINES;
            self.log_lines.drain(..excess);
        }
        self.log_version += 1;
    }

    /// Joined log text for rendering, rebuilt only when lines changed.
    fn log_text(&mut self) -> &str {
        if self.log_cache.0 != self.log_version {
            self.log_cache = (self.log_version, self.log_lines.join("\n"));
        }
        &self.log_cache.1
    }

    pub fn load_tja_list(&mut self) {
        let src_text = self.source.trim().to_owned();
        let src = PathBuf::from(&src_text);
        if !src.is_dir() {
            self.songs.clear();
            self.log(i18n::log_tr("WarnTjaNotFound").replace("{0}", &src_text));
            return;
        }
        let files = paths::collect_tja_files(&src);
        let titles = converter_core::tja::quick_titles(&files, self.lang == Lang::En);
        self.songs = files
            .iter()
            .map(|f| {
                let genre = paths::display_genre(f);
                SongEntry {
                    title: titles.get(f).cloned().unwrap_or_else(|| {
                        f.file_stem()
                            .map(|s| s.to_string_lossy().into_owned())
                            .unwrap_or_default()
                    }),
                    name: f
                        .file_stem()
                        .map(|s| s.to_string_lossy().into_owned())
                        .unwrap_or_default(),
                    genre: genre.clone(),
                    top_genre: paths::top_genre(&src, f),
                    path: f.clone(),
                    excluded: paths::is_excluded_gui_song(&src, f, &genre),
                }
            })
            .collect();
        let count = self.songs.len();
        self.log(i18n::log_tr("LogLoaded").replace("{0}", &count.to_string()));
    }

    fn reload_titles(&mut self) {
        if self.songs.is_empty() {
            return;
        }
        let song_paths: Vec<PathBuf> = self.songs.iter().map(|s| s.path.clone()).collect();
        let titles = converter_core::tja::quick_titles(&song_paths, self.lang == Lang::En);
        for song in &mut self.songs {
            if let Some(title) = titles.get(&song.path) {
                song.title = title.clone();
            }
        }
    }

    /// Language switch (`Apply-Language`): remap the preset Title ID
    /// label, preserve a free-text Title ID verbatim, reload song
    /// titles, and keep selection + search state untouched.
    pub fn apply_language(&mut self, lang: Lang) {
        if lang == self.lang {
            return;
        }
        self.lang = lang;
        if let Some(idx) = self.title_id_preset {
            self.title_id_text = i18n::tr(lang, TID_KEYS[idx]).to_owned();
        }
        self.reload_titles();
    }

    fn prune_excluded_checked(&mut self) {
        if !self.exclude_non_std {
            return;
        }
        let excluded: HashSet<PathBuf> = self
            .songs
            .iter()
            .filter(|s| s.excluded)
            .map(|s| s.path.clone())
            .collect();
        if !excluded.is_empty() {
            self.checked.retain(|p| !excluded.contains(p));
        }
    }

    /// Indexes of songs passing the exclude toggle and search text,
    /// mirroring `Refresh-ListView`.
    fn visible_indexes(&self) -> Vec<usize> {
        let q = self.search.trim().to_lowercase();
        self.songs
            .iter()
            .enumerate()
            .filter(|(_, s)| {
                if self.exclude_non_std && s.excluded {
                    return false;
                }
                if q.is_empty() {
                    return true;
                }
                s.title.to_lowercase().contains(&q)
                    || s.name.to_lowercase().contains(&q)
                    || s.genre.to_lowercase().contains(&q)
                    || s.path.to_string_lossy().to_lowercase().contains(&q)
            })
            .map(|(i, _)| i)
            .collect()
    }

    /// Genre groups for the checkbox panel, mirroring
    /// `Rebuild-GenreCheckBoxes` (exclude filter applies, search
    /// does not).
    fn genre_groups(&self) -> Vec<(String, Vec<PathBuf>)> {
        let mut groups: BTreeMap<String, Vec<PathBuf>> = BTreeMap::new();
        for song in &self.songs {
            if self.exclude_non_std && song.excluded {
                continue;
            }
            groups
                .entry(song.top_genre.clone())
                .or_default()
                .push(song.path.clone());
        }
        groups.into_iter().collect()
    }

    fn genre_state(&self, group_paths: &[PathBuf]) -> GenreTri {
        let checked = group_paths
            .iter()
            .filter(|p| self.checked.contains(*p))
            .count();
        if group_paths.is_empty() || checked == 0 {
            GenreTri::Unchecked
        } else if checked == group_paths.len() {
            GenreTri::Checked
        } else {
            GenreTri::Indeterminate
        }
    }

    fn toggle_genre(&mut self, group_paths: &[PathBuf]) {
        // PowerShell three-state click rule: indeterminate selects
        // all; checked clears; unchecked selects all.
        let select = self.genre_state(group_paths) != GenreTri::Checked;
        for p in group_paths {
            if select {
                self.checked.insert(p.clone());
            } else {
                self.checked.remove(p);
            }
        }
    }

    fn status_text(&self) -> String {
        match self.status {
            Status::Starting => self.tr("StatusStarting").to_owned(),
            Status::Progress(cur, tot) => {
                format!("{cur} / {tot} {}", self.tr("StatusSongs"))
            }
            Status::Done(0) => self.tr("StatusDone").to_owned(),
            Status::Done(code) => self.tr("StatusCodeFmt").replace("{0}", &code.to_string()),
            Status::Idle => self.tr("StatusIdle").to_owned(),
        }
    }

    fn progress_fraction(&self) -> f32 {
        if self.progress_tot == 0 {
            0.0
        } else {
            (self.progress_cur as f32 / self.progress_tot as f32).clamp(0.0, 1.0)
        }
    }

    fn is_running(&self) -> bool {
        self.child.is_some()
    }

    /// CLI argument list for a conversion run, mirroring the
    /// PowerShell GUI's argument construction (lines 1065-1092)
    /// against the Rust CLI's accepted long flags.
    fn game_version_str(&self) -> &'static str {
        paths::GAME_VERSIONS[self.game_version_preset.min(paths::GAME_VERSIONS.len() - 1)]
    }

    fn build_cli_args(&self, selected_file: &Path) -> Vec<String> {
        let tid = paths::selected_title_id(self.title_id_text.trim());
        let ver = self.game_version_str();
        let mut args: Vec<String> = vec![
            "--source-dir".into(),
            self.source.trim().to_owned(),
            "--output-dir".into(),
            self.output.trim().to_owned(),
            "--title-id".into(),
            tid.to_owned(),
            "--start-unique-id".into(),
            self.start_uid.to_string(),
            "--max-unique-id".into(),
            self.max_uid.to_string(),
            "--start-cache-slot".into(),
            self.start_slot.to_string(),
            "--max-slot-mb".into(),
            self.max_slot_mb.to_string(),
            "--max-parallel".into(),
            self.parallel.to_string(),
            "--tja-list-file".into(),
            selected_file.display().to_string(),
        ];
        args.push("--game-version".into());
        args.push(ver.to_owned());
        let base = self.base.trim();
        // JP7/US7/ASIA62 with the default JP62 base path left in the
        // field: omit the flag so the CLI resolves its version folder.
        let default_jp62_base = exe_dir().join("switch_base_readassets");
        let is_default_base = Path::new(base) == default_jp62_base.as_path();
        if !base.is_empty() && !(ver != "JP62" && is_default_base) {
            args.push("--base-read-assets-dir".into());
            args.push(base.to_owned());
        }
        if self.skip_preview {
            args.push("--skip-preview-audio".into());
        }
        if !self.skip_duplicates {
            args.push("--allow-duplicates".into());
        }
        if !self.exclude_non_std {
            args.push("--include-non-standard".into());
        }
        if self.force {
            args.push("--force".into());
        }
        if self.reset {
            args.push("--reset".into());
        }
        let sd = self.sd_sync.trim();
        if !sd.is_empty() {
            args.push("--sync-to-sd".into());
            args.push(sd.to_owned());
        }
        args
    }

    fn run(&mut self) {
        if self.checked.is_empty() {
            self.modal = Some(Modal {
                title: self.tr("ConfirmTitle").to_owned(),
                message: self.tr("WarnNoSong").to_owned(),
            });
            return;
        }
        let list_file = paths::selected_list_file();
        let mut sorted: Vec<&PathBuf> = self.checked.iter().collect();
        sorted.sort();
        let mut content = String::new();
        for p in sorted {
            content.push_str(&p.display().to_string());
            content.push('\n');
        }
        if let Err(e) = std::fs::write(&list_file, content) {
            self.log(format!("[ERR] Failed to write selected song list: {e}"));
            return;
        }
        let gui_dir = exe_dir();
        let Some(cli) = paths::find_cli_exe(&gui_dir) else {
            self.log("[ERR] tja-to-switch CLI not found next to the GUI executable.".to_owned());
            self.status = Status::Done(-1);
            return;
        };
        let source_dir = PathBuf::from(self.source.trim());
        let Some(bridge) = paths::find_bridge_dll(&gui_dir, &source_dir) else {
            self.log(
                "[ERR] Bridge.exe/Bridge.dll not found next to the GUI executable or under the game root; set BRIDGE_DLL to its path."
                    .to_owned(),
            );
            self.status = Status::Done(-1);
            return;
        };
        let args = self.build_cli_args(&list_file);
        let mut cmd = Command::new(&cli);
        cmd.args(&args)
            .current_dir(&gui_dir)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        for (key, value) in cli_bridge_env(Some(&bridge)) {
            cmd.env(key, value);
        }
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            cmd.creation_flags(CREATE_NO_WINDOW);
        }
        let mut child = match cmd.spawn() {
            Ok(c) => c,
            Err(e) => {
                self.log(format!("[ERR] Failed to start tja-to-switch: {e}"));
                self.status = Status::Done(-1);
                return;
            }
        };
        let (tx, rx) = channel::<ChildMsg>();
        if let Some(stdout) = child.stdout.take() {
            spawn_reader(stdout, tx.clone(), true);
        }
        if let Some(stderr) = child.stderr.take() {
            spawn_reader(stderr, tx.clone(), false);
        }
        drop(tx);

        self.log_lines.clear();
        self.log_version += 1;
        self.progress_cur = 0;
        self.progress_tot = self.checked.len().max(1) as u32;
        self.status = Status::Starting;
        self.child = Some(ChildHandle {
            child,
            rx,
            out_eof: false,
            err_eof: false,
            exit_code: None,
        });
    }

    fn stop(&mut self) {
        let stopped = match self.child.as_mut() {
            Some(handle) => {
                kill_tree(&mut handle.child);
                true
            }
            None => false,
        };
        if stopped {
            self.log(i18n::log_tr("LogStopped").to_owned());
        }
    }

    fn kill_child_quiet(&mut self) {
        if let Some(mut handle) = self.child.take() {
            // kill_tree includes a bounded wait, so window close
            // can never block forever on a failed kill.
            kill_tree(&mut handle.child);
        }
    }

    fn poll_child(&mut self) {
        // Drain the channel first (handle borrowed), then apply the
        // messages to log/progress state (self borrowed).
        let mut pending: Vec<ChildMsg> = Vec::new();
        {
            let Some(handle) = self.child.as_mut() else {
                return;
            };
            loop {
                match handle.rx.try_recv() {
                    Ok(msg @ (ChildMsg::Out(_) | ChildMsg::Err(_))) => pending.push(msg),
                    Ok(ChildMsg::OutEof) => handle.out_eof = true,
                    Ok(ChildMsg::ErrEof) => handle.err_eof = true,
                    Err(std::sync::mpsc::TryRecvError::Empty) => break,
                    Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                        handle.out_eof = true;
                        handle.err_eof = true;
                        break;
                    }
                }
            }
        }
        for msg in pending {
            match msg {
                ChildMsg::Out(line) => {
                    if let Some((cur, tot)) = paths::parse_progress(&line) {
                        if tot > 0 {
                            self.progress_cur = cur;
                            self.progress_tot = tot;
                            self.status = Status::Progress(cur, tot);
                        }
                    } else {
                        self.log(line);
                    }
                }
                ChildMsg::Err(line) => self.log(format!("[ERR] {line}")),
                ChildMsg::OutEof | ChildMsg::ErrEof => {}
            }
        }
        let (finished, code) = {
            let Some(handle) = self.child.as_mut() else {
                return;
            };
            if handle.exit_code.is_none() {
                if let Ok(Some(status)) = handle.child.try_wait() {
                    handle.exit_code = Some(status.code().unwrap_or(-1));
                }
            }
            match handle.exit_code {
                Some(code) if handle.out_eof && handle.err_eof => (true, code),
                _ => (false, 0),
            }
        };
        if finished {
            self.child = None;
            self.status = Status::Done(code);
            if code == 0 {
                self.log(i18n::log_tr("LogDoneOk").to_owned());
            } else {
                self.log(i18n::log_tr("LogDoneCode").replace("{0}", &code.to_string()));
            }
        }
    }

    fn select_unconverted(&mut self) {
        let exe = exe_dir();
        let targets: Vec<PathBuf> = self
            .songs
            .iter()
            .filter(|s| !(self.exclude_non_std && s.excluded))
            .map(|s| s.path.clone())
            .collect();

        // Hash availability first, mirroring the PowerShell GUI:
        // when MurmurHash2 is unavailable it logs a warning and
        // leaves the current selection untouched. The Rust port
        // gets the exact plugin hash from the bridge `compute_hash`
        // op (which loads the same plugin method); the bridge is
        // discovered without any env var (see
        // `paths::find_bridge_dll` for the candidate order).
        let source_dir = PathBuf::from(self.source.trim());
        let hashes = match compute_hashes(&targets, &exe, &source_dir) {
            Ok(h) => h,
            Err(_) => {
                self.log(i18n::log_tr("WarnNoHash").to_owned());
                return;
            }
        };

        let tid = paths::selected_title_id(self.title_id_text.trim()).to_owned();
        let out_root = PathBuf::from(self.output.trim());
        let musicdata = out_root
            .join("atmosphere")
            .join("contents")
            .join(&tid)
            .join(
            "romfs/Data/StreamingAssets/assetbundlestreamingassets/readassets/musicdata.unity3d",
        );
        let mut id_to_uid: HashMap<String, i64> = HashMap::new();
        if musicdata.is_file() {
            match load_id_to_uid(&musicdata) {
                Ok(map) => id_to_uid = map,
                Err(e) => {
                    self.log(i18n::log_tr("WarnMusicFail").replace("{0}", &e));
                }
            }
        }
        let cache_set = cache_bundle_names(&out_root);

        self.checked.clear();
        for path in &targets {
            let converted = hashes
                .get(path)
                .and_then(|id| id_to_uid.get(id))
                .is_some_and(|uid| cache_set.contains(&format!("{uid:0000}_swtaiko_001")));
            if !converted {
                self.checked.insert(path.clone());
            }
        }
        let count = self.checked.len();
        self.log(i18n::log_tr("LogUnconv").replace("{0}", &count.to_string()));
    }

    fn open_output(&mut self) {
        let mut p = PathBuf::from(self.output.trim());
        if !p.exists() {
            if let Some(parent) = p.parent() {
                p = parent.to_path_buf();
            }
        }
        if p.exists() {
            let _ = Command::new("explorer").arg(&p).spawn();
        } else {
            self.modal = Some(Modal {
                title: self.tr("InfoTitle").to_owned(),
                message: self.tr("NoOutDir").replace("{0}", &p.display().to_string()),
            });
        }
    }

    fn open_cache(&mut self) {
        let p = PathBuf::from(self.output.trim()).join("Cache Data");
        if p.exists() {
            let _ = Command::new("explorer").arg(&p).spawn();
        } else {
            self.modal = Some(Modal {
                title: self.tr("InfoTitle").to_owned(),
                message: self
                    .tr("NoCacheDir")
                    .replace("{0}", &p.display().to_string()),
            });
        }
    }
}

fn spawn_reader<R: std::io::Read + Send + 'static>(
    reader: R,
    tx: Sender<ChildMsg>,
    is_stdout: bool,
) {
    std::thread::spawn(move || {
        let mut br = BufReader::new(reader);
        let mut buf = Vec::new();
        loop {
            buf.clear();
            match br.read_until(b'\n', &mut buf) {
                Ok(0) => break,
                Ok(_) => {
                    let raw = String::from_utf8_lossy(&buf);
                    let line = raw.trim_end_matches(['\r', '\n']).to_owned();
                    let msg = if is_stdout {
                        ChildMsg::Out(line)
                    } else {
                        ChildMsg::Err(line)
                    };
                    if tx.send(msg).is_err() {
                        break;
                    }
                }
                Err(_) => break,
            }
        }
        let _ = tx.send(if is_stdout {
            ChildMsg::OutEof
        } else {
            ChildMsg::ErrEof
        });
    });
}

/// Kill a child process tree (mirrors the PowerShell runner's
/// `Kill(true)`), falling back to `Child::kill` when `taskkill`
/// cannot be spawned or reports failure, then wait for exit with
/// a bounded retry loop so callers (Stop, window close) never
/// block unboundedly on a failed kill. On timeout we give up
/// waiting rather than hang; dropping the `Child` handle then
/// detaches (Rust does not kill on drop) — a last-resort path
/// that a successful `taskkill /T /F` or `Child::kill` should
/// never reach.
fn kill_tree(child: &mut Child) {
    if matches!(child.try_wait(), Ok(Some(_))) {
        return;
    }
    let pid = child.id();
    let killed = Command::new("taskkill")
        .args(["/PID", &pid.to_string(), "/T", "/F"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false);
    if !killed {
        let _ = child.kill();
    }
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) => {
                if std::time::Instant::now() >= deadline {
                    let _ = child.kill();
                    break;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            Err(_) => break,
        }
    }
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

/// Bridge `compute_hash` batch: plugin MurmurHash2 over raw file
/// bytes, formatted `tja{hash:08x}` (the PowerShell GUI's
/// `ComputeSongIdsParallel`).
///
/// The bridge is discovered via `paths::find_bridge_dll`
/// (`$BRIDGE_DLL` → exe-dir sibling → game-root siblings; see
/// `paths::bridge_candidates` for the documented order) — no env
/// var is required for the shipped layout. No bridge anywhere is
/// an error the caller turns into the PS `WarnNoHash` log. Every
/// path after spawn cleans up the bridge child (stdin drop is
/// the bridge's EOF exit; `kill_tree` then handles success,
/// failure, and hung children alike) — the child is never
/// leaked. The response read runs on a reader thread with a
/// timeout so a hung bridge cannot block the UI thread forever.
fn compute_hashes(
    paths: &[PathBuf],
    exe_dir: &Path,
    source_dir: &Path,
) -> Result<HashMap<PathBuf, String>, String> {
    if paths.is_empty() {
        return Ok(HashMap::new());
    }
    let candidate = paths::find_bridge_dll(exe_dir, source_dir)
        .ok_or_else(|| "no Bridge.exe/Bridge.dll found".to_owned())?;
    let mut cmd = bridge_command(&candidate.path);
    if let Some(gr) = &candidate.game_root {
        cmd.arg("--game-root").arg(gr);
    }
    cmd.stdin(Stdio::piped()).stdout(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    let mut child = cmd
        .spawn()
        .map_err(|e| format!("failed to launch bridge: {e}"))?;

    // From here on, every path must clean up `child`. The outcome
    // closure owns stdin (dropped at closure return = EOF = the
    // bridge's exit signal) and hands stdout to a reader thread;
    // cleanup below runs unconditionally before any return.
    let outcome: Result<Value, String> = (|| {
        let mut stdin = child
            .stdin
            .take()
            .ok_or_else(|| "bridge stdin unavailable".to_owned())?;
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| "bridge stdout unavailable".to_owned())?;
        let (tx, rx) = std::sync::mpsc::channel::<String>();
        std::thread::spawn(move || {
            let mut br = BufReader::new(stdout);
            let mut line = String::new();
            loop {
                line.clear();
                match br.read_line(&mut line) {
                    Ok(0) | Err(_) => break,
                    Ok(_) => {
                        if tx.send(line.clone()).is_err() {
                            break;
                        }
                    }
                }
            }
        });
        let req_paths: Vec<String> = paths.iter().map(|p| p.display().to_string()).collect();
        let req = serde_json::json!({"id": 1, "op": "compute_hash", "paths": req_paths});
        writeln!(stdin, "{req}").map_err(|e| format!("write to bridge: {e}"))?;
        let _ = stdin.flush();
        let line = rx
            .recv_timeout(Duration::from_secs(120))
            .map_err(|e| format!("read from bridge: {e}"))?;
        if line.trim().is_empty() {
            return Err("bridge closed the connection unexpectedly".to_owned());
        }
        let resp: Value = serde_json::from_str(line.trim())
            .map_err(|e| format!("invalid bridge response: {e}"))?;
        Ok(resp)
    })();
    kill_tree(&mut child);
    let resp = outcome?;

    if resp.get("ok") != Some(&Value::Bool(true)) {
        return Err(resp
            .get("error")
            .and_then(Value::as_str)
            .unwrap_or("bridge compute_hash failed")
            .to_owned());
    }
    let mut out = HashMap::new();
    if let Some(items) = resp.get("items").and_then(Value::as_array) {
        for item in items {
            if let (Some(p), Some(h)) = (
                item.get("path").and_then(Value::as_str),
                item.get("hash").and_then(Value::as_u64),
            ) {
                out.insert(PathBuf::from(p), format!("tja{h:08x}"));
            }
        }
    }
    Ok(out)
}

/// First TextAsset of the output `musicdata.unity3d` bundle as
/// `id -> uniqueId`, mirroring `ExtractFirstTextAssetUtf8` +
/// the PowerShell GUI's unconverted check.
fn load_id_to_uid(musicdata: &Path) -> Result<HashMap<String, i64>, String> {
    let bundle = unityfs::read_bundle(musicdata).map_err(|e| e.to_string())?;
    let asset = bundle
        .assets
        .first()
        .ok_or_else(|| format!("no TextAsset in {}", musicdata.display()))?;
    let bytes = asset
        .data
        .strip_prefix(&[0xEF, 0xBB, 0xBF])
        .unwrap_or(&asset.data);
    let text = String::from_utf8_lossy(bytes).into_owned();
    let root: Value = serde_json::from_str(&text).map_err(|e| e.to_string())?;
    let mut map = HashMap::new();
    if let Some(items) = root.get("items").and_then(Value::as_array) {
        for item in items {
            if let (Some(id), Some(uid)) = (
                item.get("id").and_then(Value::as_str),
                item.get("uniqueId").and_then(Value::as_i64),
            ) {
                map.insert(id.to_owned(), uid);
            }
        }
    }
    Ok(map)
}

fn cache_bundle_names(out_root: &Path) -> HashSet<String> {
    let mut set = HashSet::new();
    let cache_root = out_root.join("Cache Data");
    if let Ok(entries) = std::fs::read_dir(&cache_root) {
        for entry in entries.flatten() {
            let path = entry.path();
            let name = entry.file_name().to_string_lossy().into_owned();
            if path.is_dir() && name.starts_with("SDCache.") {
                if let Ok(files) = std::fs::read_dir(&path) {
                    for f in files.flatten() {
                        if f.path().is_file() {
                            set.insert(f.file_name().to_string_lossy().into_owned());
                        }
                    }
                }
            }
        }
    }
    set
}

pub struct TjaApp {
    state: UIState,
}

impl TjaApp {
    pub fn new(lang: Lang, test_mode: bool) -> TjaApp {
        let mut state = UIState::new(lang, &exe_dir(), test_mode);
        state.load_tja_list();
        TjaApp { state }
    }
}

impl eframe::App for TjaApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        // Visuals/style are set at startup (main.rs) and re-applied
        // only when the effective theme actually changes. Setting
        // them every frame forced constant invalidation = flicker.
        let system_dark = ctx.system_theme() == Some(egui::Theme::Dark);
        let effective_dark = self.state.theme_pref.effective_dark(system_dark);
        if effective_dark != self.state.dark_effective {
            self.state.dark_effective = effective_dark;
            crate::apply_digital_agency_style(ctx, effective_dark);
        }
        self.state.poll_child();
        if self.state.child.is_some() {
            ctx.request_repaint_after(Duration::from_millis(100));
        }
        if ctx.input(|i| i.viewport().close_requested()) {
            self.state.kill_child_quiet();
        }
        if self.state.test_mode && !self.state.test_mode_done {
            self.state.test_mode_done = true;
            self.run_test_mode(ctx);
            return;
        }

        // Bottom sections are reserved first so the song list gets
        // exactly the remaining height at any window size (the old
        // screen_height-minus-magic-number sizing clipped the run
        // button and log once spacing grew).
        egui::TopBottomPanel::bottom("bottom").show(ctx, |ui| {
            self.options_ui(ui, ctx);
            self.bottom_ui(ui);
        });
        egui::CentralPanel::default().show(ctx, |ui| {
            self.paths_ui(ui);
            self.songs_ui(ui);
        });
        self.modal_ui(ctx);
    }
}

impl TjaApp {
    fn run_test_mode(&mut self, ctx: &egui::Context) {
        // Mirror of the PowerShell `-TestMode` self-check (lines
        // 1119-1149).
        let st = &mut self.state;
        let sample_title = st
            .songs
            .first()
            .map(|s| s.title.clone())
            .unwrap_or_default();
        let first_path = st.songs.first().map(|s| s.path.clone());
        let mut expected_en = String::new();
        if let Some(p) = &first_path {
            let map = converter_core::tja::quick_titles(std::slice::from_ref(p), true);
            if let Some(t) = map.get(p) {
                expected_en = t.clone();
            }
        }
        st.apply_language(Lang::En);
        let en_title = i18n::tr(Lang::En, "FormTitle").to_owned();
        let en_btn_run = i18n::tr(Lang::En, "BtnRun").to_owned();
        let en_sample_title = st
            .songs
            .first()
            .map(|s| s.title.clone())
            .unwrap_or_default();
        if !expected_en.is_empty() && en_sample_title != expected_en {
            println!("ASSERT_FAIL: English title mismatch: '{en_sample_title}' != '{expected_en}'");
        }
        if st.log_lines.iter().any(|l| i18n::contains_japanese(l)) {
            println!("ASSERT_FAIL: log contains Japanese");
        }
        if !st.songs.is_empty() && !st.log_lines.iter().any(|l| l.contains("[INFO]")) {
            println!("ASSERT_FAIL: log missing INFO line");
        }
        st.status = Status::Progress(5, 10);
        st.progress_cur = 5;
        st.progress_tot = 10;
        st.apply_language(Lang::Ja);
        let status_text = st.status_text();
        if status_text != "5 / 10 曲" {
            println!("ASSERT_FAIL: progress status not Japanese: '{status_text}'");
        }
        let skip_preview = st.skip_preview;
        println!(
            "TESTMODE_OK: Loaded={}, ListViewItems={}, SkipPreview={}, SampleTitle='{}', EnFormTitle='{}', EnRun='{}'",
            st.songs.len(),
            st.visible_indexes().len(),
            skip_preview,
            sample_title,
            en_title,
            en_btn_run
        );
        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
    }

    fn browse(&mut self, field: Field) {
        let st = &mut self.state;
        let (title_key, cur): (&str, String) = match field {
            Field::Source => ("BrowseSource", st.source.clone()),
            Field::Base => ("BrowseBase", st.base.clone()),
            Field::Output => ("BrowseOutput", st.output.clone()),
            Field::SdSync => ("BrowseSD", st.sd_sync.clone()),
        };
        let mut dialog = rfd::FileDialog::new().set_title(st.tr(title_key).to_owned());
        let cur_path = PathBuf::from(&cur);
        if !cur.is_empty() && cur_path.is_dir() {
            dialog = dialog.set_directory(cur_path);
        }
        if let Some(picked) = dialog.pick_folder() {
            let text = picked.display().to_string();
            match field {
                Field::Source => st.source = text,
                Field::Base => st.base = text,
                Field::Output => st.output = text,
                Field::SdSync => st.sd_sync = text,
            }
            if field == Field::Source {
                st.load_tja_list();
            }
        }
    }

    fn paths_ui(&mut self, ui: &mut egui::Ui) {
        let mut browsed: Option<Field> = None;
        ui.group(|ui| {
            ui.label(RichText::new(self.state.tr("GrpPaths")).strong());
            for field in [Field::Source, Field::Base, Field::Output, Field::SdSync] {
                let label_key = match field {
                    Field::Source => "LblSource",
                    Field::Base => "LblBase",
                    Field::Output => "LblOutput",
                    Field::SdSync => "LblSD",
                };
                let label_text = self.state.tr(label_key).to_owned();
                let browse_text = self.state.tr("Browse").to_owned();
                let text: &mut String = match field {
                    Field::Source => &mut self.state.source,
                    Field::Base => &mut self.state.base,
                    Field::Output => &mut self.state.output,
                    Field::SdSync => &mut self.state.sd_sync,
                };
                ui.horizontal(|ui| {
                    ui.add_sized([170.0, 20.0], egui::Label::new(label_text));
                    ui.add(
                        egui::TextEdit::singleline(text)
                            .desired_width(600.0)
                            .lock_focus(false),
                    );
                    if ui.button(browse_text).clicked() {
                        browsed = Some(field);
                    }
                });
            }
        });
        if let Some(field) = browsed {
            self.browse(field);
        }
    }

    fn songs_ui(&mut self, ui: &mut egui::Ui) {
        self.state.prune_excluded_checked();
        let mut reload = false;
        let mut check_all = false;
        let mut clear_all = false;
        let mut unconverted = false;
        let groups = self.state.genre_groups();
        let visible = self.state.visible_indexes();
        let count_text = self
            .state
            .tr("CountFmt")
            .replace("{0}", &self.state.checked.len().to_string())
            .replace("{1}", &self.state.songs.len().to_string());

        ui.group(|ui| {
            ui.label(RichText::new(self.state.tr("GrpSongs")).strong());
            ui.horizontal(|ui| {
                ui.label(self.state.tr("LblSearch").to_owned());
                ui.add(
                    egui::TextEdit::singleline(&mut self.state.search)
                        .desired_width(255.0)
                        .hint_text(""),
                );
                if ui.button(self.state.tr("Reload")).clicked() {
                    reload = true;
                }
                if ui.button(self.state.tr("CheckAll")).clicked() {
                    check_all = true;
                }
                if ui.button(self.state.tr("UncheckAll")).clicked() {
                    clear_all = true;
                }
                if ui.button(self.state.tr("SelectUnconv")).clicked() {
                    unconverted = true;
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(count_text);
                });
            });

            // Genre checkbox panel (three-state marks derived from
            // the checked set; counts from the exclude filter).
            egui::Frame::new()
                .stroke(egui::Stroke::new(1.0_f32, Color32::from_gray(150)))
                .inner_margin(4.0)
                .show(ui, |ui| {
                    egui::ScrollArea::vertical()
                        .id_salt("genres")
                        .max_height(72.0)
                        .min_scrolled_height(72.0)
                        .auto_shrink([false, true])
                        .show(ui, |ui| {
                            ui.horizontal_wrapped(|ui| {
                                for (genre, group_paths) in &groups {
                                    let mark = match self.state.genre_state(group_paths) {
                                        GenreTri::Checked => "[x]",
                                        GenreTri::Indeterminate => "[-]",
                                        GenreTri::Unchecked => "[ ]",
                                    };
                                    let label = format!("{mark} {genre} ({})", group_paths.len());
                                    if ui.button(label).clicked() {
                                        self.state.toggle_genre(group_paths);
                                    }
                                }
                            });
                        });
                });

            ui.horizontal(|ui| {
                ui.add_sized([24.0, 18.0], egui::Label::new(""));
                ui.add_sized(
                    [280.0, 18.0],
                    egui::Label::new(self.state.tr("ColTitle").to_owned()),
                );
                ui.add_sized(
                    [160.0, 18.0],
                    egui::Label::new(self.state.tr("ColGenre").to_owned()),
                );
                ui.label(self.state.tr("ColPath").to_owned());
            });

            // The bottom panel is reserved first (see update), so
            // whatever height remains here belongs to the song list.
            let list_height = (ui.available_height() - 8.0).max(60.0);
            egui::ScrollArea::vertical()
                .id_salt("songs")
                .max_height(list_height)
                .auto_shrink([false, false])
                .show_rows(ui, 20.0, visible.len(), |ui, row_range| {
                    for row in row_range {
                        let idx = visible[row];
                        let song = &self.state.songs[idx];
                        let (title, genre, path) =
                            (song.title.clone(), song.genre.clone(), song.path.clone());
                        ui.horizontal(|ui| {
                            let mut checked = self.state.checked.contains(&path);
                            if ui.checkbox(&mut checked, "").changed() {
                                if checked {
                                    self.state.checked.insert(path.clone());
                                } else {
                                    self.state.checked.remove(&path);
                                }
                            }
                            ui.add_sized([280.0, 20.0], egui::Label::new(title).truncate());
                            ui.add_sized([160.0, 20.0], egui::Label::new(genre).truncate());
                            ui.add(egui::Label::new(path.display().to_string()).truncate());
                        });
                    }
                });
        });

        if reload {
            self.state.load_tja_list();
        } else if check_all {
            let paths: Vec<PathBuf> = visible
                .iter()
                .map(|&i| self.state.songs[i].path.clone())
                .collect();
            for p in paths {
                self.state.checked.insert(p);
            }
        } else if clear_all {
            self.state.checked.clear();
        } else if unconverted {
            self.state.select_unconverted();
        }
    }

    fn options_ui(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let mut lang_changed: Option<Lang> = None;
        let mut theme_changed: Option<ThemePref> = None;
        ui.group(|ui| {
            ui.label(RichText::new(self.state.tr("GrpOpts")).strong());
            ui.horizontal(|ui| {
                ui.label(self.state.tr("LblTid").to_owned());
                let st = &mut self.state;
                let selected = st.title_id_text.clone();
                egui::ComboBox::from_id_salt("tid")
                    .selected_text(selected)
                    .width(250.0)
                    .show_ui(ui, |ui| {
                        for (i, key) in TID_KEYS.iter().enumerate() {
                            let label = i18n::tr(st.lang, key);
                            if ui
                                .selectable_label(st.title_id_preset == Some(i), label)
                                .clicked()
                            {
                                st.title_id_preset = Some(i);
                                st.title_id_text = label.to_owned();
                            }
                        }
                    });
                let tid_changed = ui
                    .add(egui::TextEdit::singleline(&mut st.title_id_text).desired_width(180.0))
                    .changed();
                if tid_changed {
                    st.title_id_preset = TID_KEYS
                        .iter()
                        .position(|k| i18n::tr(st.lang, k) == st.title_id_text);
                }
                ui.label("バージョン:");
                let ver_selected = paths::GAME_VERSIONS[st.game_version_preset.min(3)];
                egui::ComboBox::from_id_salt("gamever")
                    .selected_text(ver_selected)
                    .width(95.0)
                    .show_ui(ui, |ui| {
                        for (i, v) in paths::GAME_VERSIONS.iter().enumerate() {
                            if ui
                                .selectable_label(st.game_version_preset == i, *v)
                                .clicked()
                            {
                                st.game_version_preset = i;
                            }
                        }
                    });
            });
            // The WinForms Title ID combo is itself the text field;
            // egui combos are not editable, so the presets live on
            // the row above and the free-text field sits with the
            // mode checkboxes on their own row.
            ui.horizontal(|ui| {
                let st = &mut self.state;
                {
                    let label = i18n::tr(st.lang, "SkipPreview").to_owned();
                    ui.checkbox(&mut st.skip_preview, label);
                }
                {
                    let label = i18n::tr(st.lang, "Force").to_owned();
                    ui.checkbox(&mut st.force, label);
                }
                {
                    let label = i18n::tr(st.lang, "Reset").to_owned();
                    ui.checkbox(&mut st.reset, label);
                }
            });
            ui.horizontal(|ui| {
                let st = &mut self.state;
                ui.label(st.tr("LblStartSlot").to_owned());
                ui.add(egui::DragValue::new(&mut st.start_slot).range(1..=98));
                ui.label(st.tr("LblMaxSlotMB").to_owned());
                ui.add(egui::DragValue::new(&mut st.max_slot_mb).range(1..=3900));
                ui.label(st.tr("LblStartUid").to_owned());
                ui.add(egui::DragValue::new(&mut st.start_uid).range(0..=99999));
                ui.label(st.tr("LblMaxUid").to_owned());
                ui.add(egui::DragValue::new(&mut st.max_uid).range(1..=99999));
                ui.label(st.tr("LblParallel").to_owned());
                let cores = std::thread::available_parallelism()
                    .map(|n| n.get())
                    .unwrap_or(1)
                    .max(1) as u32;
                ui.add(egui::DragValue::new(&mut st.parallel).range(1..=cores));
            });
            ui.horizontal(|ui| {
                let st = &mut self.state;
                {
                    let label = i18n::tr(st.lang, "SkipDuplicates").to_owned();
                    ui.checkbox(&mut st.skip_duplicates, label);
                }
                {
                    let label = i18n::tr(st.lang, "ExcludeNonStd").to_owned();
                    ui.checkbox(&mut st.exclude_non_std, label);
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let cur = st.lang;
                    let selected = i18n::tr(cur, if cur == Lang::Ja { "LangJa" } else { "LangEn" });
                    egui::ComboBox::from_id_salt("lang")
                        .selected_text(selected)
                        .width(110.0)
                        .show_ui(ui, |ui| {
                            for cand in [Lang::Ja, Lang::En] {
                                let key = if cand == Lang::Ja { "LangJa" } else { "LangEn" };
                                let label = i18n::tr(cur, key);
                                if ui.selectable_label(cur == cand, label).clicked() && cur != cand
                                {
                                    lang_changed = Some(cand);
                                }
                            }
                        });
                    ui.label(st.tr("LblLang").to_owned());
                    let cur_theme = st.theme_pref;
                    let theme_selected = i18n::tr(cur, cur_theme.key());
                    egui::ComboBox::from_id_salt("theme")
                        .selected_text(theme_selected)
                        .width(110.0)
                        .show_ui(ui, |ui| {
                            for cand in [ThemePref::System, ThemePref::Light, ThemePref::Dark] {
                                let label = i18n::tr(cur, cand.key());
                                if ui.selectable_label(cur_theme == cand, label).clicked()
                                    && cur_theme != cand
                                {
                                    theme_changed = Some(cand);
                                }
                            }
                        });
                    ui.label(st.tr("LblTheme").to_owned());
                });
            });
            ui.label(RichText::new(self.state.tr("Note").to_owned()).color(
                if self.state.dark_effective {
                    Color32::from_gray(178)
                } else {
                    Color32::from_gray(110)
                },
            ));
        });
        if let Some(lang) = lang_changed {
            self.state.apply_language(lang);
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(
                self.state.tr("FormTitle").to_owned(),
            ));
        }
        if let Some(pref) = theme_changed {
            self.state.theme_pref = pref;
            ctx.set_theme(match pref {
                ThemePref::System => egui::ThemePreference::System,
                ThemePref::Light => egui::ThemePreference::Light,
                ThemePref::Dark => egui::ThemePreference::Dark,
            });
            // update() re-applies the style when the effective
            // theme flips; force the repaint check next frame.
            ctx.request_repaint();
        }
    }

    fn bottom_ui(&mut self, ui: &mut egui::Ui) {
        let mut run = false;
        let mut stop = false;
        let mut open_out = false;
        let mut open_cache = false;
        let running = self.state.is_running();
        ui.horizontal(|ui| {
            let run_btn = egui::Button::new(
                RichText::new(self.state.tr("BtnRun").to_owned()).color(Color32::WHITE),
            )
            .fill(if self.state.dark_effective {
                Color32::from_rgb(0x2B, 0x5C, 0xE6)
            } else {
                Color32::from_rgb(0x00, 0x18, 0xA8)
            });
            if ui.add_enabled(!running, run_btn).clicked() {
                run = true;
            }
            if ui
                .add_enabled(
                    running,
                    egui::Button::new(self.state.tr("BtnStop").to_owned()),
                )
                .clicked()
            {
                stop = true;
            }
            if ui.button(self.state.tr("BtnOpenOut").to_owned()).clicked() {
                open_out = true;
            }
            if ui
                .button(self.state.tr("BtnOpenCache").to_owned())
                .clicked()
            {
                open_cache = true;
            }
            // Custom bar: egui's stock ProgressBar track blends
            // into the light theme background.
            let (rect, _) = ui.allocate_exact_size(egui::vec2(280.0, 20.0), egui::Sense::hover());
            let painter = ui.painter().clone();
            painter.rect_filled(rect, 3.0, Color32::from_gray(205));
            let frac = self.state.progress_fraction();
            if frac > 0.0 {
                let fill_rect = egui::Rect::from_min_size(
                    rect.min,
                    egui::vec2(rect.width() * frac, rect.height()),
                );
                painter.rect_filled(
                    fill_rect,
                    3.0,
                    if self.state.dark_effective {
                        Color32::from_rgb(0x2B, 0x5C, 0xE6)
                    } else {
                        Color32::from_rgb(0x00, 0x18, 0xA8)
                    },
                );
            }
            painter.rect_stroke(
                rect,
                3.0,
                egui::Stroke::new(1.0_f32, Color32::from_gray(150)),
                egui::StrokeKind::Inside,
            );
            ui.label(self.state.status_text());
        });

        // Log view: light neutral panel with dark monospace text
        // (Digital Agency neutral palette). One cached label, not a
        // widget per line — rebuilding up to 10k labels + string
        // clones at 10fps while converting caused flicker.
        let log_text = self.state.log_text().to_owned();
        let (log_fill, log_text_color) = if self.state.dark_effective {
            (
                Color32::from_rgb(0x26, 0x26, 0x26),
                Color32::from_rgb(0xE8, 0xE8, 0xE8),
            )
        } else {
            (
                Color32::from_rgb(0xF2, 0xF2, 0xF2),
                Color32::from_rgb(0x1A, 0x1A, 0x1A),
            )
        };
        egui::Frame::new()
            .fill(log_fill)
            .stroke(egui::Stroke::new(
                1.0_f32,
                Color32::from_rgb(0x8A, 0x8A, 0x8A),
            ))
            .corner_radius(egui::CornerRadius::same(4))
            .inner_margin(8.0)
            .show(ui, |ui| {
                egui::ScrollArea::vertical()
                    .id_salt("log")
                    .max_height(130.0)
                    .auto_shrink([false, true])
                    .stick_to_bottom(true)
                    .show(ui, |ui| {
                        ui.label(RichText::new(log_text).color(log_text_color).monospace());
                    });
            });

        if run {
            self.state.run();
        } else if stop {
            self.state.stop();
        } else if open_out {
            self.state.open_output();
        } else if open_cache {
            self.state.open_cache();
        }
    }

    fn modal_ui(&mut self, ctx: &egui::Context) {
        let Some(modal) = self.state.modal.clone() else {
            return;
        };
        let mut close = false;
        egui::Window::new(modal.title.clone())
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
            .show(ctx, |ui| {
                ui.label(&modal.message);
                ui.horizontal(|ui| {
                    if ui.button("OK").clicked() {
                        close = true;
                    }
                });
            });
        if close {
            self.state.modal = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state_with(n: u32) -> UIState {
        let mut s = UIState::new(Lang::Ja, Path::new("x"), false);
        s.parallel = n;
        s
    }

    #[test]
    fn cli_args_mirror_checkbox_inversions() {
        let mut s = state_with(4);
        s.base = String::new();
        s.source = "C:\\songs".into();
        s.output = "C:\\out".into();
        s.skip_duplicates = true;
        s.exclude_non_std = true;
        let args = s.build_cli_args(Path::new("list.txt"));
        assert!(args.contains(&"--source-dir".to_string()));
        assert!(args.contains(&"--title-id".to_string()));
        assert!(args.contains(&"0100BCA0135A0000".to_string()));
        assert!(!args.contains(&"--allow-duplicates".to_string()));
        assert!(!args.contains(&"--include-non-standard".to_string()));
        assert!(!args.contains(&"--sync-to-sd".to_string()));
        assert!(!args.contains(&"--base-read-assets-dir".to_string()));
        assert!(!args.contains(&"--skip-preview-audio".to_string()));

        s.skip_duplicates = false;
        s.exclude_non_std = false;
        s.skip_preview = true;
        s.force = true;
        s.reset = true;
        s.base = "C:\\base".into();
        s.sd_sync = "E:\\".into();
        let args = s.build_cli_args(Path::new("list.txt"));
        for flag in [
            "--allow-duplicates",
            "--include-non-standard",
            "--skip-preview-audio",
            "--force",
            "--reset",
            "--sync-to-sd",
            "--base-read-assets-dir",
        ] {
            assert!(args.contains(&flag.to_string()), "missing {flag}");
        }
        let sd_pos = args.iter().position(|a| a == "--sync-to-sd").unwrap();
        assert_eq!(args[sd_pos + 1], "E:\\");
    }

    #[test]
    fn game_version_args_and_base_omission() {
        let mut s = state_with(4);
        s.base = exe_dir().join("switch_base_readassets").display().to_string();
        let args = s.build_cli_args(Path::new("list.txt"));
        assert!(args.contains(&"--game-version".to_string()));
        assert!(args.contains(&"JP62".to_string()));
        assert!(args.contains(&"--base-read-assets-dir".to_string()));

        s.game_version_preset = 2; // US7
        let args = s.build_cli_args(Path::new("list.txt"));
        assert!(args.contains(&"US7".to_string()));
        assert!(!args.contains(&"--base-read-assets-dir".to_string()));

        s.base = "C:\\custom".into();
        let args = s.build_cli_args(Path::new("list.txt"));
        assert!(args.contains(&"--base-read-assets-dir".to_string()));
        assert!(args.contains(&"C:\\custom".to_string()));
    }

    #[test]
    fn genre_tri_state_and_language_preserves_selection() {
        let mut s = state_with(1);
        let a = PathBuf::from("a.tja");
        let b = PathBuf::from("b.tja");
        s.songs = vec![
            SongEntry {
                title: "A".into(),
                name: "a".into(),
                genre: "pop".into(),
                top_genre: "pop".into(),
                path: a.clone(),
                excluded: false,
            },
            SongEntry {
                title: "B".into(),
                name: "b".into(),
                genre: "pop".into(),
                top_genre: "pop".into(),
                path: b.clone(),
                excluded: false,
            },
        ];
        s.checked.insert(a.clone());
        s.search = "A".into();
        let group = vec![a.clone(), b.clone()];
        assert_eq!(s.genre_state(&group), GenreTri::Indeterminate);
        s.toggle_genre(&group); // indeterminate -> select all
        assert_eq!(s.genre_state(&group), GenreTri::Checked);
        s.toggle_genre(&group); // checked -> clear
        assert_eq!(s.genre_state(&group), GenreTri::Unchecked);

        s.checked.insert(a.clone());
        s.title_id_text = "DEADBEEF01020304".into();
        s.title_id_preset = None;
        s.apply_language(Lang::En);
        assert!(s.checked.contains(&a));
        assert_eq!(s.search, "A");
        assert_eq!(s.title_id_text, "DEADBEEF01020304");

        // Preset Title ID remaps to the new language's label.
        s.title_id_preset = Some(1);
        s.title_id_text = i18n::tr(Lang::En, "TidUsEu").to_owned();
        s.apply_language(Lang::Ja);
        assert_eq!(s.title_id_text, i18n::tr(Lang::Ja, "TidUsEu"));
    }

    #[test]
    fn kill_tree_on_exited_child_returns() {
        // Already-exited children must short-circuit via try_wait
        // (no taskkill, no bounded-wait hang).
        let mut child = Command::new("cmd")
            .args(["/C", "exit", "0"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("spawn cmd");
        child.wait().expect("wait cmd");
        kill_tree(&mut child);
    }

    #[test]
    fn theme_pref_effective_mapping() {
        assert!(ThemePref::System.effective_dark(true));
        assert!(!ThemePref::System.effective_dark(false));
        assert!(!ThemePref::Light.effective_dark(true));
        assert!(ThemePref::Dark.effective_dark(false));
    }

    #[test]
    fn cli_bridge_env_cases() {
        assert_eq!(cli_bridge_env(None), Vec::<(&'static str, PathBuf)>::new());
        let sibling = paths::BridgeCandidate {
            path: PathBuf::from("tool/Bridge.dll"),
            game_root: None,
        };
        assert_eq!(
            cli_bridge_env(Some(&sibling)),
            vec![("BRIDGE_DLL", PathBuf::from("tool/Bridge.dll"))]
        );
        let with_root = paths::BridgeCandidate {
            path: PathBuf::from("tool/Bridge.dll"),
            game_root: Some(PathBuf::from("game")),
        };
        assert_eq!(
            cli_bridge_env(Some(&with_root)),
            vec![
                ("BRIDGE_DLL", PathBuf::from("tool/Bridge.dll")),
                ("GAME_ROOT", PathBuf::from("game")),
            ]
        );
    }

    #[test]
    fn compute_hashes_empty_paths_needs_no_bridge() {
        let hashes =
            compute_hashes(&[], Path::new("no-such-exe-dir"), Path::new("x")).expect("empty batch");
        assert!(hashes.is_empty());
    }
}

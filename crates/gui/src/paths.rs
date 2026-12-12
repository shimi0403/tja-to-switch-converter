//! Default paths, CLI lookup, TJA discovery, and small parsing
//! helpers shared by the GUI. Mirrors the path derivations of
//! `tja_to_switch_gui.ps1` (lines 65-86, 161-189, 854-890).

use std::path::{Path, PathBuf};

/// Default field values derived from the executable directory,
/// mirroring `tja_to_switch_gui.ps1:65-86`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Defaults {
    pub source: PathBuf,
    pub base: PathBuf,
    pub output: PathBuf,
}

/// Walk up from `exe_dir`'s parent (at most 4 levels, as the
/// PowerShell GUI does) looking for a folder pair containing both
/// `TekaSongs` and `BepInEx`; return where the walk stops.
pub fn game_root_from(exe_dir: &Path) -> PathBuf {
    let mut candidate = exe_dir
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_else(|| exe_dir.to_path_buf());
    for _ in 0..4 {
        if candidate.join("TekaSongs").is_dir() && candidate.join("BepInEx").is_dir() {
            break;
        }
        match candidate.parent() {
            Some(parent) => candidate = parent.to_path_buf(),
            None => break,
        }
    }
    candidate
}

fn desktop_dir() -> PathBuf {
    if let Some(profile) = std::env::var_os("USERPROFILE") {
        if !profile.is_empty() {
            return PathBuf::from(profile).join("Desktop");
        }
    }
    if let Some(home) = std::env::var_os("HOME") {
        if !home.is_empty() {
            return PathBuf::from(home).join("Desktop");
        }
    }
    PathBuf::from("Desktop")
}

/// Selectable game versions (index = GUI preset). Mirrors the CLI's
/// `-GameVersion` values and the PowerShell standalone base folders.
pub const GAME_VERSIONS: [&str; 4] = ["JP62", "JP7", "US7", "ASIA62"];

/// Standalone base folder name for a game version.
pub fn version_base_dir_name(version: &str) -> &'static str {
    match version {
        "JP7" => "switch_base_readassets_jp7",
        "US7" => "switch_base_readassets_us7",
        "ASIA62" => "switch_base_readassets_asia62",
        _ => "switch_base_readassets",
    }
}

pub fn defaults(exe_dir: &Path) -> Defaults {
    let game_root = game_root_from(exe_dir);
    let custom_base = exe_dir.join("switch_base_readassets");
    let desktop_shin = desktop_dir().join("ShinUltramix-v8");
    let base = if custom_base.join("musicdata.unity3d").is_file() {
        custom_base
    } else if desktop_shin.is_dir() {
        desktop_shin
    } else {
        PathBuf::new()
    };
    Defaults {
        source: game_root.join("TekaSongs").join("TJAsongs"),
        base,
        output: exe_dir.join("switch_output"),
    }
}

/// Candidate locations for the `tja-to-switch` CLI binary, in order:
/// next to the GUI executable, then the sibling `debug`/`release`
/// target directories (for `cargo run` layouts).
pub fn cli_candidates(exe_dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for dir in [
        exe_dir.to_path_buf(),
        exe_dir.join("..").join("debug"),
        exe_dir.join("..").join("release"),
    ] {
        out.push(dir.join("tja-to-switch.exe"));
        out.push(dir.join("tja-to-switch"));
    }
    out
}

/// Locate the CLI binary: `$TJA_TO_SWITCH_EXE` override first (the
/// same env-var convention the CLI pipeline uses for `BRIDGE_DLL`),
/// then [`cli_candidates`], then `$PATH`.
pub fn find_cli_exe(exe_dir: &Path) -> Option<PathBuf> {
    if let Some(v) = std::env::var_os("TJA_TO_SWITCH_EXE") {
        if !v.is_empty() {
            let p = PathBuf::from(v);
            if p.is_file() {
                return Some(p);
            }
        }
    }
    for cand in cli_candidates(exe_dir) {
        if cand.is_file() {
            return Some(cand);
        }
    }
    let path_var = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path_var) {
        for name in ["tja-to-switch.exe", "tja-to-switch"] {
            let p = dir.join(name);
            if p.is_file() {
                return Some(p);
            }
        }
    }
    None
}

/// One located bridge candidate: the bridge executable/dll to run
/// (`Bridge.exe` apphost launched directly, `Bridge.dll` via
/// `dotnet`), plus the game-root hint to pass as `--game-root`
/// (the bridge itself also honours `$GAME_ROOT` / upward
/// discovery, but an explicit hint removes the ambiguity).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BridgeCandidate {
    pub path: PathBuf,
    pub game_root: Option<PathBuf>,
}

fn ancestors_incl(start: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut cur = Some(start.to_path_buf());
    while let Some(p) = cur {
        cur = p.parent().map(Path::to_path_buf);
        out.push(p);
    }
    out
}

/// Find the game root by walking up from each start directory
/// (in order) looking for `BepInEx\plugins\RF.TekaTeka\RF.TekaTeka.dll`
/// — the plugin the PS GUI auto-loads (`tja_to_switch_gui.ps1:90-107`).
/// `is_file` is injected so tests can fake the filesystem.
pub fn find_game_root_with<F: Fn(&Path) -> bool>(starts: &[&Path], is_file: &F) -> Option<PathBuf> {
    for start in starts {
        if start.as_os_str().is_empty() {
            continue;
        }
        for ancestor in ancestors_incl(start) {
            let plugin = ancestor.join("BepInEx/plugins/RF.TekaTeka/RF.TekaTeka.dll");
            if is_file(&plugin) {
                return Some(ancestor);
            }
        }
    }
    None
}

/// Ordered bridge candidates. Order (first existing wins in
/// [`find_bridge_with`]):
/// 1. `$BRIDGE_DLL` env override (game-root hint: `$GAME_ROOT`,
///    else the derived root);
/// 2. `Bridge.exe`, then `Bridge.dll`, next to the GUI executable
///    (the shipped release layout: GUI exe + CLI exe + bridge
///    together; see `scripts/package-release.ps1`);
/// 3. game-root derivation — `$GAME_ROOT` env, else walk up from
///    the TJA source dir, then the current dir, then the exe dir,
///    looking for the plugin DLL (see [`find_game_root_with`]) —
///    yielding `Bridge.exe`/`Bridge.dll` in the game root and
///    next to the plugin DLL.
///
/// Pure over the injected inputs and `is_file` predicate.
pub fn bridge_candidates<F: Fn(&Path) -> bool>(
    env_bridge: Option<&Path>,
    env_game_root: Option<&Path>,
    exe_dir: &Path,
    source_dir: &Path,
    current_dir: &Path,
    is_file: &F,
) -> Vec<BridgeCandidate> {
    let derived_root = env_game_root
        .map(Path::to_path_buf)
        .or_else(|| find_game_root_with(&[source_dir, current_dir, exe_dir], is_file));
    let mut out: Vec<BridgeCandidate> = Vec::new();
    let mut push = |dll: PathBuf, game_root: Option<PathBuf>| {
        if !out.iter().any(|c| c.path == dll) {
            out.push(BridgeCandidate {
                path: dll,
                game_root,
            });
        }
    };
    if let Some(env_dll) = env_bridge.filter(|p| !p.as_os_str().is_empty()) {
        push(env_dll.to_path_buf(), derived_root.clone());
    }
    push(exe_dir.join("Bridge.exe"), derived_root.clone());
    push(exe_dir.join("Bridge.dll"), derived_root.clone());
    if let Some(root) = &derived_root {
        push(root.join("Bridge.exe"), Some(root.clone()));
        push(root.join("Bridge.dll"), Some(root.clone()));
        push(
            root.join("BepInEx/plugins/RF.TekaTeka/Bridge.dll"),
            Some(root.clone()),
        );
    }
    out
}

/// First existing bridge candidate from [`bridge_candidates`],
/// with the env/dir inputs faked by the caller (tests).
pub fn find_bridge_with<F: Fn(&Path) -> bool>(
    env_bridge: Option<&Path>,
    env_game_root: Option<&Path>,
    exe_dir: &Path,
    source_dir: &Path,
    current_dir: &Path,
    is_file: &F,
) -> Option<BridgeCandidate> {
    bridge_candidates(
        env_bridge,
        env_game_root,
        exe_dir,
        source_dir,
        current_dir,
        is_file,
    )
    .into_iter()
    .find(|c| is_file(&c.path))
}

/// Locate the bridge for Select-Unconverted from the real
/// environment: `$BRIDGE_DLL` / `$GAME_ROOT` overrides, the exe
/// directory, the TJA source field, and the current dir, using
/// real filesystem existence checks.
pub fn find_bridge_dll(exe_dir: &Path, source_dir: &Path) -> Option<BridgeCandidate> {
    let env_bridge = std::env::var_os("BRIDGE_DLL")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from);
    let env_game_root = std::env::var_os("GAME_ROOT")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from);
    let current_dir = std::env::current_dir().unwrap_or_default();
    find_bridge_with(
        env_bridge.as_deref(),
        env_game_root.as_deref(),
        exe_dir,
        source_dir,
        &current_dir,
        &|p: &Path| p.is_file(),
    )
}

/// `Get-SelectedTitleId` (`tja_to_switch_gui.ps1:628-630`): the
/// first whitespace-separated token of the Title ID combo text.
pub fn selected_title_id(text: &str) -> &str {
    text.split_whitespace().next().unwrap_or("")
}

/// Parse a `PROGRESS:cur/total` line exactly as the PowerShell GUI
/// timer does (`^PROGRESS:(\d+)/(\d+)$`, line 1017).
pub fn parse_progress(line: &str) -> Option<(u32, u32)> {
    let rest = line
        .trim_end_matches(['\r', '\n'])
        .strip_prefix("PROGRESS:")?;
    let (cur, tot) = rest.split_once('/')?;
    if cur.is_empty()
        || tot.is_empty()
        || !cur.bytes().all(|b| b.is_ascii_digit())
        || !tot.bytes().all(|b| b.is_ascii_digit())
    {
        return None;
    }
    Some((cur.parse().ok()?, tot.parse().ok()?))
}

/// The temporary checked-songs list handed to the CLI
/// (`$env:TEMP\tja_switch_selected.txt`, line 485).
pub fn selected_list_file() -> PathBuf {
    std::env::temp_dir().join("tja_switch_selected.txt")
}

/// Recursively collect `*.tja` files under `source`, skipping any
/// `.cache` or `ESE_clone` folder (lines 863-865), sorted by path
/// for a stable listing (the PowerShell order is unspecified).
pub fn collect_tja_files(source: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    collect_into(source, &mut out);
    out.sort();
    out
}

fn collect_into(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.eq_ignore_ascii_case(".cache") || name.eq_ignore_ascii_case("ESE_clone") {
                continue;
            }
            collect_into(&path, out);
        } else if path
            .extension()
            .map(|e| e.eq_ignore_ascii_case("tja"))
            .unwrap_or(false)
        {
            out.push(path);
        }
    }
}

/// Genre shown in the list: the name of the folder above the song's
/// own folder (`$f.Directory.Parent.Name`, lines 870-871).
pub fn display_genre(file: &Path) -> String {
    file.parent()
        .and_then(|dir| dir.parent())
        .and_then(|dir| dir.file_name())
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// Top genre grouping key: first component of the source-relative
/// path, or `(root)` for files directly under the source (lines
/// 872-874).
pub fn top_genre(source: &Path, file: &Path) -> String {
    match file.strip_prefix(source) {
        Ok(rel) if rel.components().count() > 1 => rel
            .components()
            .next()
            .map(|c| c.as_os_str().to_string_lossy().into_owned())
            .unwrap_or_else(|| "(root)".to_owned()),
        _ => "(root)".to_owned(),
    }
}

/// `Test-ExcludedGuiSong` (lines 719-729): build the
/// relative-directory/genre target string and apply the same
/// exclusion tokens (`converter_core::metadata::is_excluded`).
pub fn is_excluded_gui_song(source: &Path, file: &Path, genre: &str) -> bool {
    let rel_dir = match file.strip_prefix(source) {
        Ok(rel) => rel
            .parent()
            .map(|p| {
                p.components()
                    .map(|c| c.as_os_str().to_string_lossy().into_owned())
                    .collect::<Vec<_>>()
                    .join("/")
            })
            .unwrap_or_default(),
        Err(_) => String::new(),
    };
    let target = if rel_dir.is_empty() {
        genre.to_owned()
    } else {
        format!("{rel_dir}/{genre}")
    };
    converter_core::metadata::is_excluded(&target, "")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_progress_cases() {
        assert_eq!(parse_progress("PROGRESS:3/10"), Some((3, 10)));
        assert_eq!(parse_progress("PROGRESS:0/0"), Some((0, 0)));
        assert_eq!(parse_progress("PROGRESS:3/10\r"), Some((3, 10)));
        assert_eq!(parse_progress("PROGRESS:3"), None);
        assert_eq!(parse_progress("PROGRESS:/10"), None);
        assert_eq!(parse_progress("PROGRESS:3/10 "), None);
        assert_eq!(parse_progress(" PROGRESS:3/10"), None);
        assert_eq!(parse_progress("INFO PROGRESS:3/10"), None);
        assert_eq!(parse_progress("PROGRESS:-1/10"), None);
        assert_eq!(parse_progress(""), None);
    }

    #[test]
    fn selected_title_id_cases() {
        assert_eq!(
            selected_title_id("0100BCA0135A0000 (JP)"),
            "0100BCA0135A0000"
        );
        assert_eq!(
            selected_title_id("  01006B0016AD6000  "),
            "01006B0016AD6000"
        );
        assert_eq!(selected_title_id(""), "");
        assert_eq!(selected_title_id("   "), "");
    }

    fn temp_tree(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("tja-gui-test-{}-{tag}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create temp tree");
        dir
    }

    #[test]
    fn collect_skips_cache_and_clone_dirs() {
        let root = temp_tree("collect");
        let src = root.join("src");
        for rel in [
            "pop/song/a.tja",
            "pop/song/b.TJA",
            ".cache/c.tja",
            "x/ESE_clone/d.tja",
            "x/keep/e.tja",
            "x/keep/f.txt",
        ] {
            let p = src.join(rel);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(&p, b"TITLE: x\n").unwrap();
        }
        let files = collect_tja_files(&src);
        let names: Vec<String> = files
            .iter()
            .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
            .collect();
        assert_eq!(
            names,
            vec!["a.tja".to_owned(), "b.TJA".to_owned(), "e.tja".to_owned()]
        );

        let a = src.join("pop/song/a.tja");
        assert_eq!(display_genre(&a), "pop");
        assert_eq!(top_genre(&src, &a), "pop");
        let root_file = src.join("root.tja");
        assert_eq!(top_genre(&src, &root_file), "(root)");

        let dojo = src.join("08 dojo/song/g.tja");
        assert!(is_excluded_gui_song(&src, &dojo, "dojo"));
        assert!(!is_excluded_gui_song(&src, &a, "pop"));

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn bridge_candidate_ordering_and_discovery() {
        use std::collections::HashSet;
        // Injected fake filesystem: only these paths "exist".
        let exe_dir = PathBuf::from("tool");
        let game = PathBuf::from("game");
        let source = game.join("TekaSongs/TJAsongs/pop/song");
        let cwd = PathBuf::from("elsewhere");
        let plugin_dll = game.join("BepInEx/plugins/RF.TekaTeka/RF.TekaTeka.dll");
        let env_dll = PathBuf::from("env/Bridge.dll");
        let exe_sibling = exe_dir.join("Bridge.dll");
        let exe_sibling_exe = exe_dir.join("Bridge.exe");
        let root_sibling = game.join("Bridge.dll");
        let root_sibling_exe = game.join("Bridge.exe");
        let plugin_sibling = game.join("BepInEx/plugins/RF.TekaTeka/Bridge.dll");

        let all: HashSet<PathBuf> = [
            plugin_dll.clone(),
            env_dll.clone(),
            exe_sibling.clone(),
            exe_sibling_exe.clone(),
            root_sibling.clone(),
            root_sibling_exe.clone(),
            plugin_sibling.clone(),
        ]
        .into_iter()
        .collect();
        let exists = |p: &Path| all.contains(p);

        // Candidate order: env override, exe sibling, then
        // game-root siblings (root, plugin dir). Game root derived
        // by walking up from the TJA source to the plugin DLL.
        let cands = bridge_candidates(Some(&env_dll), None, &exe_dir, &source, &cwd, &exists);
        let dlls: Vec<PathBuf> = cands.iter().map(|c| c.path.clone()).collect();
        assert_eq!(
            dlls,
            vec![
                env_dll.clone(),
                exe_sibling_exe.clone(),
                exe_sibling.clone(),
                root_sibling_exe.clone(),
                root_sibling.clone(),
                plugin_sibling.clone()
            ]
        );
        assert!(
            cands
                .iter()
                .all(|c| c.game_root.as_deref() == Some(game.as_path())),
            "every candidate should carry the derived game root: {cands:?}"
        );

        // find_bridge_dll: first existing candidate wins.
        let pick = |existing: &[PathBuf], env: Option<&Path>, game_env: Option<&Path>| {
            let set: HashSet<PathBuf> = existing.iter().cloned().collect();
            find_bridge_with(env, game_env, &exe_dir, &source, &cwd, &|p: &Path| {
                set.contains(p)
            })
        };
        assert_eq!(
            pick(
                &[env_dll.clone(), exe_sibling.clone()],
                Some(&env_dll),
                None
            )
            .map(|c| c.path),
            Some(env_dll.clone())
        );
        // Env override set but missing on disk: fall through.
        assert_eq!(
            pick(&[exe_sibling.clone()], Some(&env_dll), None).map(|c| c.path),
            Some(exe_sibling.clone())
        );
        // No exe sibling: game-root sibling, hint = derived root.
        let found = pick(&[plugin_dll.clone(), root_sibling.clone()], None, None)
            .expect("game-root sibling should be found");
        assert_eq!(found.path, root_sibling);
        assert_eq!(found.game_root.as_deref(), Some(game.as_path()));
        // Only the plugin-dir sibling exists.
        assert_eq!(
            pick(&[plugin_dll.clone(), plugin_sibling.clone()], None, None).map(|c| c.path),
            Some(plugin_sibling.clone())
        );
        // GAME_ROOT env alone (no plugin marker) still yields the
        // game-root sibling candidate with that root as hint.
        let found = pick(&[root_sibling.clone()], None, Some(&game))
            .expect("GAME_ROOT env should yield root sibling");
        assert_eq!(found.path, root_sibling);
        assert_eq!(found.game_root.as_deref(), Some(game.as_path()));
        // Nothing exists anywhere: no bridge.
        assert_eq!(pick(&[], None, None), None);
    }

    #[test]
    fn defaults_find_custom_base_and_game_root() {
        let root = temp_tree("defaults");
        std::fs::create_dir_all(root.join("TekaSongs")).unwrap();
        std::fs::create_dir_all(root.join("BepInEx")).unwrap();
        let exe_dir = root.join("tool").join("bin");
        std::fs::create_dir_all(exe_dir.join("switch_base_readassets")).unwrap();
        std::fs::write(
            exe_dir.join("switch_base_readassets/musicdata.unity3d"),
            b"x",
        )
        .unwrap();

        let d = defaults(&exe_dir);
        assert_eq!(d.source, root.join("TekaSongs/TJAsongs"));
        assert_eq!(d.base, exe_dir.join("switch_base_readassets"));
        assert_eq!(d.output, exe_dir.join("switch_output"));

        let cands = cli_candidates(&exe_dir);
        assert_eq!(cands[0], exe_dir.join("tja-to-switch.exe"));
        assert_eq!(cands[1], exe_dir.join("tja-to-switch"));

        let _ = std::fs::remove_dir_all(&root);
    }
}

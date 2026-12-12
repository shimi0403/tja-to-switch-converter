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

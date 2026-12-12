//! Argument-parsing tests (Task 4 Step 1). Invocation forms mirror the
//! PowerShell tool (`tja_to_switch.ps1:1-28`), which the GUI drives with
//! single-dash long names such as `-SourceDir`.

use std::path::PathBuf;
use std::process::Command;

use cli::args::{parse_args_from, Args, GameVersion};

fn parse(argv: &[&str]) -> Args {
    parse_args_from(argv.iter().copied())
        .unwrap_or_else(|e| panic!("unexpected parse error for {argv:?}: {e}"))
}

#[test]
fn parses_ps_style_value_flags() {
    let args = parse(&[
        "tja-to-switch",
        "-SourceDir",
        "X",
        "-OutputDir",
        "Y",
        "-TitleId",
        "0100BCA0135A0000",
        "-MaxParallel",
        "8",
    ]);
    assert_eq!(args.source_dir, PathBuf::from("X"));
    assert_eq!(args.output_dir, Some(PathBuf::from("Y")));
    assert_eq!(args.title_id, "0100BCA0135A0000");
    assert_eq!(args.max_parallel, 8);
}

#[test]
fn parses_switch_flag() {
    let args = parse(&["tja-to-switch", "-SourceDir", "X", "-SkipPreviewAudio"]);
    assert!(args.skip_preview_audio);
    let args = parse(&["tja-to-switch", "-SourceDir", "X"]);
    assert!(!args.skip_preview_audio);
}

#[test]
fn missing_source_dir_exits_nonzero_and_names_option() {
    let bin = env!("CARGO_BIN_EXE_tja-to-switch");
    let output = Command::new(bin)
        .arg("-OutputDir")
        .arg("Y")
        .output()
        .expect("run binary");
    assert!(!output.status.success(), "exit must be non-zero");
    let stderr = String::from_utf8_lossy(&output.stderr).to_lowercase();
    assert!(
        stderr.contains("source"),
        "stderr must name the missing option, got: {stderr}"
    );
}

#[test]
fn ps_defaults() {
    let args = parse(&["tja-to-switch", "-SourceDir", "X"]);
    assert_eq!(args.title_id, "0100BCA0135A0000");
    assert_eq!(args.start_unique_id, 0);
    assert_eq!(args.max_unique_id, 9999);
    assert_eq!(args.start_cache_slot, 1);
    assert_eq!(args.max_slot_mb, 3800);
    assert_eq!(args.max_parallel, 0);
    assert_eq!(args.pack_name, "shimix");
    assert_eq!(args.credit_name, "shimi");
    assert_eq!(args.dlc_key, "HkX8sA53LnJi");
    assert_eq!(args.limit, 0);
    assert!(!args.reset && !args.force && !args.allow_duplicates);
    assert!(!args.include_non_standard && !args.keep_external_songs);
    assert!(!args.fast_mode && !args.skip2p_fumen && !args.skip_practice_csv);
}

#[test]
fn double_dash_and_kebab_forms() {
    let args = parse(&[
        "tja-to-switch",
        "--source-dir",
        "S",
        "--SkipPreviewAudio",
        "--max-parallel=4",
    ]);
    assert_eq!(args.source_dir, PathBuf::from("S"));
    assert!(args.skip_preview_audio);
    assert_eq!(args.max_parallel, 4);
}

#[test]
fn keep_shin_ultramix_alias_and_switch_value_syntax() {
    let args = parse(&["tja-to-switch", "-SourceDir", "X", "-KeepShinUltramix"]);
    assert!(args.keep_external_songs);

    let args = parse(&["tja-to-switch", "-SourceDir", "X", "-Reset:false"]);
    assert!(!args.reset);

    let args = parse(&["tja-to-switch", "-SourceDir", "X", "-Reset:true"]);
    assert!(args.reset);
}

#[test]
fn game_version_defaults_and_forms() {
    let args = parse(&["tja-to-switch", "-SourceDir", "X"]);
    assert_eq!(args.game_version, GameVersion::Jp62);
    assert_eq!(args.game_version.base_dir_name(), "switch_base_readassets");

    let args = parse(&["tja-to-switch", "-SourceDir", "X", "-GameVersion", "JP7"]);
    assert_eq!(args.game_version, GameVersion::Jp7);
    assert_eq!(args.game_version.base_dir_name(), "switch_base_readassets_jp7");

    let args = parse(&["tja-to-switch", "--source-dir", "X", "--game-version", "us7"]);
    assert_eq!(args.game_version, GameVersion::Us7);
    assert_eq!(args.game_version.base_dir_name(), "switch_base_readassets_us7");

    let args = parse(&["tja-to-switch", "-SourceDir", "X", "-GameVersion", "ASIA62"]);
    assert_eq!(args.game_version, GameVersion::Asia62);
    assert_eq!(
        args.game_version.base_dir_name(),
        "switch_base_readassets_asia62"
    );

    let err = parse_args_from(["tja-to-switch", "-SourceDir", "X", "-GameVersion", "JP9"])
        .expect_err("unknown game version must fail");
    assert!(err.to_string().contains("JP9") || err.to_string().contains("jp9"), "{err}");
}

#[test]
fn unknown_flag_is_an_error() {
    let err = parse_args_from(["tja-to-switch", "-SourceDir", "X", "-NopeFlag"])
        .expect_err("unknown flag must fail");
    assert!(err.to_string().contains("NopeFlag"), "{err}");
}

//! Synthetic end-to-end smoke test: no game data, no bridge process
//! (zero TJA files means the bridge is never spawned; `BRIDGE_DLL`
//! only has to be set). Base bundles are synthetic UnityFS bundles
//! written with `unityfs` itself, using the same structurally-valid
//! type-blob fabrication as `unityfs/tests/roundtrip.rs`.

use std::fs;
use std::path::{Path, PathBuf};

use cli::args::parse_args_from;
use cli::pipeline::{run, PipelineError};
use unityfs::{write_bundle, BundleAsset, BundleData};

fn synthetic_type_blob(class_id: i32, with_tree: bool) -> Vec<u8> {
    let mut b = Vec::new();
    b.extend_from_slice(&class_id.to_le_bytes());
    b.push(0);
    b.extend_from_slice(&(-1i16).to_le_bytes());
    b.extend_from_slice(&[class_id as u8; 16]);
    if with_tree {
        b.extend_from_slice(&1i32.to_le_bytes());
        b.extend_from_slice(&5i32.to_le_bytes());
        b.extend_from_slice(&[0xABu8; 32]);
        b.extend_from_slice(b"name\0");
        b.extend_from_slice(&1i32.to_le_bytes());
        b.extend_from_slice(&7i32.to_le_bytes());
    } else {
        b.extend_from_slice(&0i32.to_le_bytes());
        b.extend_from_slice(&0i32.to_le_bytes());
        b.extend_from_slice(&0i32.to_le_bytes());
    }
    b
}

fn write_synthetic_bundle(dir: &Path, file: &str, bundle_name: &str, asset_name: &str, json: &str) {
    let data = BundleData {
        bundle_name: bundle_name.to_owned(),
        unity_version: "2020.3.26f1".to_owned(),
        target_platform: 38,
        type_blobs: vec![
            synthetic_type_blob(142, false),
            synthetic_type_blob(49, true),
        ],
        assets: vec![BundleAsset {
            container_key: format!(
                "assets/assetbundlestreamingassets/readassets/{asset_name}.bytes"
            ),
            asset_name: asset_name.to_owned(),
            data: json.as_bytes().to_vec(),
            path_id: 0,
        }],
    };
    write_bundle(&dir.join(file), &data).expect("write synthetic bundle");
}

fn temp_root(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("cli-pipeline-smoke-{}-{tag}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("temp dir");
    dir
}

#[test]
fn missing_bridge_then_empty_run() {
    let root = temp_root("run");
    let base = root.join("base");
    let source = root.join("songs");
    let output = root.join("out");
    fs::create_dir_all(&base).unwrap();
    fs::create_dir_all(&source).unwrap();

    write_synthetic_bundle(
        &base,
        "musicdata.unity3d",
        "assetbundlestreamingassets/readassets/musicdata.unity3d",
        "musicdata",
        "{\"items\":[]}",
    );
    write_synthetic_bundle(
        &base,
        "songdata.unity3d",
        "assetbundlestreamingassets/readassets/songdata.unity3d",
        "songdata",
        "{\"items\":[]}",
    );
    write_synthetic_bundle(
        &base,
        "worddata.unity3d",
        "assetbundlestreamingassets/readassets/worddata.unity3d",
        "worddata",
        "{\"items\":[]}",
    );
    write_synthetic_bundle(
        &base,
        "initialpossessiondata.unity3d",
        "assetbundlestreamingassets/readassets/initialpossessiondata.unity3d",
        "initialpossessiondata",
        "{\"items\":[]}",
    );
    write_synthetic_bundle(
        &base,
        "extra.unity3d",
        "extra.unity3d",
        "extra",
        "{\"items\":[]}",
    );

    let args = parse_args_from([
        "tja-to-switch",
        "-SourceDir",
        source.to_str().unwrap(),
        "-OutputDir",
        output.to_str().unwrap(),
        "-BaseReadAssetsDir",
        base.to_str().unwrap(),
    ])
    .expect("parse args");

    // No BRIDGE_DLL: clear MissingBridge error, no panic.
    std::env::remove_var("BRIDGE_DLL");
    match run(&args) {
        Err(PipelineError::MissingBridge(msg)) => {
            assert!(
                msg.contains("BRIDGE_DLL"),
                "message must name BRIDGE_DLL: {msg}"
            );
        }
        Err(e) => panic!("expected MissingBridge, got: {e}"),
        Ok(_) => panic!("expected MissingBridge error"),
    }

    // BRIDGE_DLL set (never spawned with zero TJA files): clean run,
    // metadata bundles written, unmanaged bundle copied.
    std::env::set_var("BRIDGE_DLL", root.join("Bridge.dll"));
    let summary = run(&args).expect("empty pipeline run");
    assert_eq!(summary.converted, 0);
    assert_eq!(summary.skipped, 0);
    assert!(summary.slots.is_empty());

    let readassets = output
        .join("atmosphere")
        .join("contents")
        .join("0100BCA0135A0000")
        .join("romfs")
        .join("Data")
        .join("StreamingAssets")
        .join("assetbundlestreamingassets")
        .join("readassets");
    for f in [
        "musicdata.unity3d",
        "songdata.unity3d",
        "worddata.unity3d",
        "initialpossessiondata.unity3d",
        "extra.unity3d",
    ] {
        assert!(readassets.join(f).is_file(), "missing output {f}");
    }

    // Bad TitleId is a clean error, not a panic. (Validated before the
    // bridge check; BRIDGE_DLL is set here.)
    let bad = parse_args_from([
        "tja-to-switch",
        "-SourceDir",
        source.to_str().unwrap(),
        "-TitleId",
        "NOT-HEX",
    ])
    .expect("parse args");
    match run(&bad) {
        Err(PipelineError::InvalidTitleId(t)) => assert_eq!(t, "NOT-HEX"),
        other => panic!("expected InvalidTitleId, got {other:?}"),
    }

    std::env::remove_var("BRIDGE_DLL");
    let _ = fs::remove_dir_all(&root);
}

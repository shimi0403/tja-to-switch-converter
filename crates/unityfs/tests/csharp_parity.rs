//! Opt-in byte-parity check against the C# writer in `UnityFsHelper.cs`.
//!
//! Generate the fixture with a temporary C# program that calls
//! `UnityFsHelper.WriteBundle(fixturePath, "parity.unity3d", assets,
//! typeBlob49, typeBlob142)` with the same assets / type blobs as
//! `fixture_bundle()` below, then run:
//!
//! ```text
//! CSHARP_FIXTURE=<path-to-fixture> cargo test -p unityfs --test csharp_parity -- --ignored
//! ```
//!
//! The Rust side sets `bundle_name = "parity.unity3d"` on `BundleData`
//! (the AssetBundle object name / CAB-MD5 input, as in C#) but writes to a
//! differently-named output file, so byte equality does not depend on the
//! output file name.
//! Skipped (passes trivially) when `CSHARP_FIXTURE` is unset.

use std::path::PathBuf;

use unityfs::bundle::{write_bundle, BundleAsset, BundleData};

/// Same synthetic type entry as in `roundtrip.rs::synthetic_type_blob`.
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

fn fixture_bundle() -> BundleData {
    BundleData {
        bundle_name: "parity.unity3d".to_string(),
        unity_version: "2020.3.26f1".to_string(),
        target_platform: 38,
        type_blobs: vec![
            synthetic_type_blob(142, false),
            synthetic_type_blob(49, true),
        ],
        assets: vec![
            BundleAsset {
                container_key: "assets/test/longer_name.bytes".to_string(),
                asset_name: "longer_name".to_string(),
                data: (0..5000u32).map(|i| (i % 251) as u8).collect(),
                path_id: 0,
            },
            BundleAsset {
                container_key: "assets/test/a.bytes".to_string(),
                asset_name: "a".to_string(),
                data: b"tiny".to_vec(),
                path_id: 0,
            },
            BundleAsset {
                container_key: "assets/test/empty.bytes".to_string(),
                asset_name: "empty".to_string(),
                data: Vec::new(),
                path_id: 0,
            },
        ],
    }
}

#[test]
#[ignore = "opt-in C# parity check; set CSHARP_FIXTURE"]
fn csharp_writer_bytes_match() {
    let fixture = match std::env::var_os("CSHARP_FIXTURE") {
        Some(v) if !v.is_empty() => PathBuf::from(v),
        _ => return, // skipped when unset
    };
    let expected = std::fs::read(&fixture).expect("read CSHARP_FIXTURE");

    let dir = std::env::temp_dir().join(format!("unityfs_parity_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("rust_written_output.bin"); // != bundle_name on purpose
    write_bundle(&path, &fixture_bundle()).unwrap();
    let got = std::fs::read(&path).unwrap();
    let _ = std::fs::remove_file(&path);

    assert_eq!(got.len(), expected.len(), "bundle length differs");
    if got != expected {
        let first = got
            .iter()
            .zip(expected.iter())
            .position(|(a, b)| a != b)
            .unwrap_or(usize::MAX);
        panic!(
            "Rust bundle bytes differ from C# fixture at offset {first}: \
             rust={:#04x} csharp={:#04x}",
            got.get(first).copied().unwrap_or(0),
            expected.get(first).copied().unwrap_or(0)
        );
    }
}

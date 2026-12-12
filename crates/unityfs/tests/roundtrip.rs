use std::path::PathBuf;

use unityfs::bundle::{read_bundle, write_bundle, BundleAsset, BundleData};
use unityfs::lz4::{compress, decompress};

/// Deterministic xorshift64 PRNG so fixtures need no extra crates.
fn random_bytes(len: usize, seed: u64) -> Vec<u8> {
    let mut state = seed | 1;
    let mut out = Vec::with_capacity(len);
    while out.len() < len {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        out.extend_from_slice(&state.to_le_bytes());
    }
    out.truncate(len);
    out
}

fn text_bytes(len: usize) -> Vec<u8> {
    let phrase = b"The quick brown fox jumps over the lazy dog. 0123456789\n";
    let mut out = Vec::with_capacity(len);
    while out.len() < len {
        out.extend_from_slice(phrase);
    }
    out.truncate(len);
    out
}

#[test]
fn lz4_decompress_rejects_malformed() {
    // Token promises 5 literals, only 1 byte follows.
    assert!(decompress(&[0x50, 0x01]).is_err());
    // Match offset (5) points before the start of the output (2 bytes).
    assert!(decompress(&[0x20, b'a', b'b', 0x05, 0x00]).is_err());
}

#[test]
fn read_bundle_rejects_non_unityfs() {
    let path = temp_bundle_path("not_a_bundle.bin");
    std::fs::write(&path, b"definitely not a bundle").unwrap();
    assert!(read_bundle(&path).is_err());
    let _ = std::fs::remove_file(&path);
}

#[test]
fn lz4_roundtrip_empty() {
    let data: Vec<u8> = Vec::new();
    assert_eq!(decompress(&compress(&data)).unwrap(), data);
}

#[test]
fn lz4_roundtrip_three_bytes() {
    let data = vec![0xAAu8, 0xBB, 0xCC];
    assert_eq!(decompress(&compress(&data)).unwrap(), data);
}

#[test]
fn lz4_roundtrip_200kb_text() {
    let data = text_bytes(200 * 1024);
    assert_eq!(decompress(&compress(&data)).unwrap(), data);
}

/// Build a structurally valid SerializedFile v22 type entry (class id,
/// stripped flag, script index, old-type hash, empty/partly-filled type
/// tree). Mirrors what `ParseSerializedFile` walks over.
pub(crate) fn synthetic_type_blob(class_id: i32, with_tree: bool) -> Vec<u8> {
    let mut b = Vec::new();
    b.extend_from_slice(&class_id.to_le_bytes());
    b.push(0); // isStrippedType
    b.extend_from_slice(&(-1i16).to_le_bytes()); // scriptIndex
    b.extend_from_slice(&[class_id as u8; 16]); // old type hash
    if with_tree {
        b.extend_from_slice(&1i32.to_le_bytes()); // node count
        b.extend_from_slice(&5i32.to_le_bytes()); // string buffer size
        b.extend_from_slice(&[0xABu8; 32]); // one 32-byte node (v22)
        b.extend_from_slice(b"name\0"); // string buffer
        b.extend_from_slice(&1i32.to_le_bytes()); // dependency count (v>=21)
        b.extend_from_slice(&7i32.to_le_bytes()); // one dependency
    } else {
        b.extend_from_slice(&0i32.to_le_bytes()); // node count
        b.extend_from_slice(&0i32.to_le_bytes()); // string buffer size
        b.extend_from_slice(&0i32.to_le_bytes()); // dependency count (v>=21)
    }
    b
}

fn fixture_bundle() -> BundleData {
    BundleData {
        unity_version: "2020.3.26f1".to_string(),
        target_platform: 38,
        // File order: 142 (AssetBundle) first, then 49 (TextAsset).
        type_blobs: vec![
            synthetic_type_blob(142, false),
            synthetic_type_blob(49, true),
        ],
        assets: vec![
            // Intentionally unsorted; the writer sorts by container key
            // (C# `OrderBy(ContainerKey, Ordinal)`).
            BundleAsset {
                container_key: "assets/test/longer_name.bytes".to_string(),
                asset_name: "longer_name".to_string(),
                data: text_bytes(5000),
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

fn temp_bundle_path(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("unityfs_tests_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    dir.join(name)
}

#[test]
fn bundle_roundtrip() {
    let path = temp_bundle_path("roundtrip.unity3d");
    let _ = std::fs::remove_file(&path);
    let data = fixture_bundle();
    write_bundle(&path, &data).unwrap();
    let back = read_bundle(&path).unwrap();

    assert_eq!(back.unity_version, data.unity_version);
    assert_eq!(back.target_platform, data.target_platform);
    assert_eq!(back.type_blobs, data.type_blobs);
    assert_eq!(back.assets.len(), data.assets.len());

    // Sorted by container key; path ids reassigned 2,3,4 in that order.
    let mut expected = data.assets.clone();
    expected.sort_by(|a, b| a.container_key.cmp(&b.container_key));
    for (i, (got, want)) in back.assets.iter().zip(expected.iter()).enumerate() {
        assert_eq!(got.container_key, want.container_key, "asset {i} key");
        assert_eq!(got.asset_name, want.asset_name, "asset {i} name");
        assert_eq!(got.data, want.data, "asset {i} data");
        assert_eq!(got.path_id, 2 + i as i64, "asset {i} path_id");
    }
    let _ = std::fs::remove_file(&path);
}

#[test]
fn bundle_roundtrip_no_assets() {
    let path = temp_bundle_path("empty_bundle.unity3d");
    let _ = std::fs::remove_file(&path);
    let mut data = fixture_bundle();
    data.assets.clear();
    write_bundle(&path, &data).unwrap();
    let back = read_bundle(&path).unwrap();
    assert!(back.assets.is_empty());
    assert_eq!(back.type_blobs, data.type_blobs);
    let _ = std::fs::remove_file(&path);
}

/// Parse just enough of the UnityFS header + blocks-info (at EOF, flags
/// 0xC0/0xC2 as written by `write_bundle`) to inspect data-block flags:
/// returns (uncompressed_size, compressed_size, block_flags) per block.
fn written_block_meta(path: &std::path::Path) -> Vec<(u32, u32, u16)> {
    let bytes = std::fs::read(path).unwrap();
    let mut pos = 0usize;
    let read_cstr = |bytes: &[u8], pos: &mut usize| {
        while bytes[*pos] != 0 {
            *pos += 1;
        }
        *pos += 1;
    };
    let be32 = |bytes: &[u8], pos: &mut usize| -> u32 {
        let v = u32::from_be_bytes(bytes[*pos..*pos + 4].try_into().unwrap());
        *pos += 4;
        v
    };
    read_cstr(&bytes, &mut pos); // "UnityFS"
    let _ver = be32(&bytes, &mut pos);
    read_cstr(&bytes, &mut pos); // version player
    read_cstr(&bytes, &mut pos); // version engine
    pos += 8; // total size
    let c_info_sz = be32(&bytes, &mut pos) as usize;
    let _u_info_sz = be32(&bytes, &mut pos);
    let flags = be32(&bytes, &mut pos);

    let info_raw = &bytes[bytes.len() - c_info_sz..];
    let info = if flags & 0x3F == 2 {
        decompress(info_raw).unwrap()
    } else {
        info_raw.to_vec()
    };
    assert_eq!(flags & 0x80, 0x80, "blocks info must be at EOF (0xC0/0xC2)");

    let mut ip = 16usize; // skip hash
    let count = be32(&info, &mut ip);
    let mut blocks = Vec::new();
    for _ in 0..count {
        let u = be32(&info, &mut ip);
        let c = be32(&info, &mut ip);
        let f = u16::from_be_bytes(info[ip..ip + 2].try_into().unwrap());
        ip += 2;
        blocks.push((u, c, f));
    }
    blocks
}

#[test]
fn bundle_incompressible_block_stored_uncompressed() {
    let path = temp_bundle_path("incompressible.unity3d");
    let _ = std::fs::remove_file(&path);
    let mut data = fixture_bundle();
    data.assets = vec![BundleAsset {
        container_key: "assets/test/random.bytes".to_string(),
        asset_name: "random".to_string(),
        data: random_bytes(300 * 1024, 0xDEAD_BEEF_CAFE_F00D),
        path_id: 0,
    }];
    write_bundle(&path, &data).unwrap();

    let blocks = written_block_meta(&path);
    assert!(
        blocks
            .iter()
            .any(|&(u, c, f)| u == 131072 && c == u && f & 0x3F == 0),
        "a full 128 KB incompressible block must be stored raw, blocks: {blocks:?}"
    );

    let back = read_bundle(&path).unwrap();
    assert_eq!(back.assets.len(), 1);
    assert_eq!(back.assets[0].data, data.assets[0].data);
    let _ = std::fs::remove_file(&path);
}

#[test]
fn lz4_roundtrip_200kb_random() {
    let data = random_bytes(200 * 1024, 0x1234_5678_9ABC_DEF0);
    assert_eq!(decompress(&compress(&data)).unwrap(), data);
    // Compressible text must actually shrink.
    let text = text_bytes(200 * 1024);
    assert!(compress(&text).len() < text.len());
}

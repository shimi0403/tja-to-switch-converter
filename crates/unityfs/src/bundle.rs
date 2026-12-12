//! UnityFS v7 bundle read/write, ported from `ReadBundle` / `WriteBundle`
//! in `UnityFsHelper.cs`. Bytes must match the C# writer exactly:
//! 16-byte-aligned header, 128 KB blocks (LZ4 flag 2, or raw flag 0 when a
//! 4 KB probe shows the block is incompressible), blocks-info at EOF with
//! flags 0xC2 (LZ4 info) / 0xC0 (raw info), and the `CAB-<md5>` node name.

use std::path::Path;

use md5::{Digest, Md5};

use crate::lz4::{self, Lz4Error};
use crate::serialized::{build_serialized_file, parse_serialized_file, Reader};

const CHUNK_SIZE: usize = 131072; // 128 KB
const DEFAULT_UNITY_VERSION: &str = "2020.3.26f1";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BundleAsset {
    pub container_key: String,
    pub asset_name: String,
    pub data: Vec<u8>,
    pub path_id: i64,
}

/// `type_blobs` is in SerializedFile order (142 first, then 49 for bundles
/// written by this crate). Each blob's first i32 (little-endian) is its
/// class id, which is how the writer tells 142 from 49.
///
/// `bundle_name` is the AssetBundle object name (C#'s separate
/// `WriteBundle` parameter, e.g. `"0001_swtaiko_001.unity3d"`): it is
/// written into the AssetBundle object and hashed (MD5) for the CAB node
/// name, independently of the output path's file name. On read it is
/// captured from the AssetBundle object.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BundleData {
    pub bundle_name: String,
    pub unity_version: String,
    pub target_platform: i32,
    pub type_blobs: Vec<Vec<u8>>,
    pub assets: Vec<BundleAsset>,
}

#[derive(Debug)]
pub enum BundleError {
    Io(std::io::Error),
    InvalidData(String),
    Unsupported(String),
    Lz4(Lz4Error),
}

impl std::fmt::Display for BundleError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            BundleError::Io(e) => write!(f, "I/O error: {e}"),
            BundleError::InvalidData(m) => write!(f, "invalid bundle: {m}"),
            BundleError::Unsupported(m) => write!(f, "unsupported bundle: {m}"),
            BundleError::Lz4(e) => write!(f, "LZ4 error: {e}"),
        }
    }
}

impl std::error::Error for BundleError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            BundleError::Io(e) => Some(e),
            BundleError::Lz4(e) => Some(e),
            _ => None,
        }
    }
}

impl From<std::io::Error> for BundleError {
    fn from(e: std::io::Error) -> Self {
        BundleError::Io(e)
    }
}

impl From<Lz4Error> for BundleError {
    fn from(e: Lz4Error) -> Self {
        BundleError::Lz4(e)
    }
}

fn invalid<T>(msg: impl Into<String>) -> Result<T, BundleError> {
    Err(BundleError::InvalidData(msg.into()))
}

/// Port of `ReadBundle`.
pub fn read_bundle(path: &Path) -> Result<BundleData, BundleError> {
    let data = std::fs::read(path)?;
    let mut r = Reader::new(&data);

    let sig = r.c_str();
    if sig != "UnityFS" {
        return invalid(format!("Not a UnityFS bundle: {}", path.display()));
    }

    let ver = r.u32_be()?;
    let _ver_player = r.c_str();
    let _ver_engine = r.c_str();
    let _size = r.u64_be()?;
    let c_info_sz = r.u32_be()? as usize;
    let u_info_sz = r.u32_be()? as usize;
    let flags = r.u32_be()?;

    if ver >= 7 {
        r.align(16);
    }

    let comp_type = flags & 0x3F;
    let at_end = flags & 0x80 != 0;

    let (info_raw, mut blocks_start): (Vec<u8>, usize) = if at_end {
        if c_info_sz > data.len() {
            return invalid("blocks-info size exceeds file size");
        }
        (data[data.len() - c_info_sz..].to_vec(), r.pos)
    } else {
        let raw = r.bytes(c_info_sz)?.to_vec();
        let start = r.pos;
        (raw, start)
    };

    if flags & 0x200 != 0 {
        blocks_start = (blocks_start + 15) & !15;
    }

    let info: Vec<u8> = if comp_type == 0 {
        info_raw
    } else if comp_type == 2 || comp_type == 3 {
        let dec = lz4::decompress(&info_raw)?;
        if dec.len() != u_info_sz {
            return invalid(format!(
                "blocks-info decompressed length {} != expected {u_info_sz}",
                dec.len()
            ));
        }
        dec
    } else {
        return Err(BundleError::Unsupported(format!(
            "Unsupported UnityFS info compression: {comp_type}"
        )));
    };

    let mut ir = Reader::new(&info);
    ir.skip(16)?; // 16-byte hash
    let block_count = ir.u32_be()? as usize;
    let mut blocks: Vec<(u32, u32, u16)> = Vec::with_capacity(block_count.min(1 << 20));
    for _ in 0..block_count {
        let u_sz = ir.u32_be()?;
        let c_sz = ir.u32_be()?;
        let b_flags = ir.u16_be()?;
        blocks.push((u_sz, c_sz, b_flags));
    }

    let node_count = ir.u32_be()?;
    if node_count == 0 {
        return invalid("UnityFS has no directory nodes.");
    }
    // The C# reader only ever reads the first directory node.
    let node_off = ir.u64_be()?;
    let node_sz = ir.u64_be()?;
    let _node_flags = ir.u32_be()?;
    let _node_path = ir.c_str();

    // No up-front reservation from untrusted header sizes: `raw` grows by
    // validated block lengths only (each checked against the file / its
    // declared uncompressed size below).
    let mut raw: Vec<u8> = Vec::new();
    let mut bp = blocks_start;
    for &(u_sz, c_sz, b_flags) in &blocks {
        let c_sz = c_sz as usize;
        let end = bp
            .checked_add(c_sz)
            .ok_or_else(|| BundleError::InvalidData("block data offset overflow".into()))?;
        if end > data.len() {
            return invalid("block data extends past end of file");
        }
        let chunk = &data[bp..end];
        bp = end;
        let bc = b_flags & 0x3F;
        if bc == 0 {
            if c_sz as u64 != u_sz as u64 {
                return invalid(format!(
                    "raw block compressed size {c_sz} != uncompressed size {u_sz}"
                ));
            }
            raw.extend_from_slice(chunk);
        } else if bc == 2 || bc == 3 {
            let dec = lz4::decompress(chunk)?;
            if dec.len() as u64 != u_sz as u64 {
                return invalid(format!(
                    "block decompressed length {} != expected {u_sz}",
                    dec.len()
                ));
            }
            raw.extend_from_slice(&dec);
        } else {
            return Err(BundleError::Unsupported(format!(
                "Unsupported UnityFS block compression: {bc}"
            )));
        }
    }

    let node_end = node_off
        .checked_add(node_sz)
        .ok_or_else(|| BundleError::InvalidData("serialized file node offset overflow".into()))?;
    if node_end > raw.len() as u64 {
        return invalid("serialized file node extends past decompressed data");
    }
    parse_serialized_file(&raw[node_off as usize..node_end as usize])
}

/// Split `type_blobs` into (142, 49). Identification uses the class id in
/// each blob's first i32 LE; if the ids are not recognizably {142, 49} the
/// positional convention `[0] = 142, [1] = 49` (file order) is used.
fn select_type_blobs(blobs: &[Vec<u8>]) -> Result<(&[u8], &[u8]), BundleError> {
    if blobs.len() != 2 {
        return invalid(format!(
            "type_blobs must contain exactly 2 blobs (142 and 49), got {}",
            blobs.len()
        ));
    }
    let class_id = |b: &[u8]| -> Option<i32> {
        b.get(0..4)
            .map(|c| i32::from_le_bytes([c[0], c[1], c[2], c[3]]))
    };
    let (a, b) = (&blobs[0], &blobs[1]);
    match (class_id(a), class_id(b)) {
        (Some(142), Some(49)) => Ok((a, b)),
        (Some(49), Some(142)) => Ok((b, a)),
        _ => Ok((a, b)),
    }
}

fn cab_name(bundle_name: &str) -> String {
    let digest = Md5::digest(bundle_name.as_bytes());
    let mut s = String::with_capacity(36);
    s.push_str("CAB-");
    for byte in digest {
        s.push_str(&format!("{byte:02x}"));
    }
    s
}

/// Port of `WriteBundle` with an explicit bundle name (the AssetBundle
/// object name and CAB-MD5 input), mirroring the C# parameter.
fn write_bundle_named(
    path: &Path,
    bundle_name: &str,
    data: &BundleData,
) -> Result<(), BundleError> {
    let (type_blob142, type_blob49) = select_type_blobs(&data.type_blobs)?;

    // C# sorts by ContainerKey with StringComparer.Ordinal; for UTF-8 keys
    // byte order matches scalar-value order. PathIds are reassigned 2..N+1
    // in sorted order during SerializedFile construction.
    let mut sorted: Vec<&BundleAsset> = data.assets.iter().collect();
    sorted.sort_by(|a, b| a.container_key.cmp(&b.container_key));

    let unity_version = if data.unity_version.is_empty() {
        DEFAULT_UNITY_VERSION
    } else {
        &data.unity_version
    };

    let sf = build_serialized_file(
        bundle_name,
        unity_version,
        data.target_platform,
        type_blob142,
        type_blob49,
        &sorted,
    );
    let cab = cab_name(bundle_name);

    // Compress the SerializedFile in 128 KB blocks. A 4 KB probe skips the
    // full LZ4 pass for incompressible (e.g. HCA audio) blocks.
    let mut block_datas: Vec<Vec<u8>> = Vec::new();
    let mut block_meta: Vec<(u32, u32, u16)> = Vec::new();
    for slice in sf.chunks(CHUNK_SIZE) {
        let u_sz = slice.len();
        let try_full = if u_sz >= 4096 {
            lz4::compress(&slice[..4096]).len() < 4064
        } else {
            true
        };
        if try_full {
            let comp = lz4::compress(slice);
            if comp.len() < u_sz {
                block_meta.push((u_sz as u32, comp.len() as u32, 2));
                block_datas.push(comp);
                continue;
            }
        }
        block_meta.push((u_sz as u32, u_sz as u32, 0));
        block_datas.push(slice.to_vec());
    }

    let mut u_info: Vec<u8> = Vec::new();
    u_info.extend_from_slice(&[0u8; 16]); // uncompressedDataHash
    u_info.extend_from_slice(&(block_meta.len() as u32).to_be_bytes());
    for &(u_sz, c_sz, b_flags) in &block_meta {
        u_info.extend_from_slice(&u_sz.to_be_bytes());
        u_info.extend_from_slice(&c_sz.to_be_bytes());
        u_info.extend_from_slice(&b_flags.to_be_bytes());
    }
    u_info.extend_from_slice(&1u32.to_be_bytes()); // nodeCount = 1
    u_info.extend_from_slice(&0u64.to_be_bytes()); // offset
    u_info.extend_from_slice(&(sf.len() as u64).to_be_bytes()); // size
    u_info.extend_from_slice(&4u32.to_be_bytes()); // node flags (serialized file)
    u_info.extend_from_slice(cab.as_bytes());
    u_info.push(0);

    let c_info_comp = lz4::compress(&u_info);
    let (c_info, archive_flags): (&[u8], u32) = if c_info_comp.len() < u_info.len() {
        (&c_info_comp, 0xC2) // blocksInfo at end + combined + LZ4
    } else {
        (&u_info, 0xC0) // blocksInfo at end + combined + None
    };

    // "UnityFS\0" + ver + "5.x.x\0" + engine + size/cInfo/uInfo/flags.
    let header_base_len = 8 + 4 + 6 + (unity_version.len() + 1) + 8 + 4 + 4 + 4;
    let aligned_header_len = (header_base_len + 15) & !15;
    let blocks_total: usize = block_datas.iter().map(Vec::len).sum();
    let total_size = (aligned_header_len + blocks_total + c_info.len()) as u64;

    if let Some(dir) = path.parent() {
        if !dir.as_os_str().is_empty() {
            std::fs::create_dir_all(dir)?;
        }
    }

    let mut out: Vec<u8> = Vec::with_capacity(total_size as usize);
    out.extend_from_slice(b"UnityFS\0");
    out.extend_from_slice(&7u32.to_be_bytes());
    out.extend_from_slice(b"5.x.x\0");
    out.extend_from_slice(unity_version.as_bytes());
    out.push(0);
    out.extend_from_slice(&total_size.to_be_bytes());
    out.extend_from_slice(&(c_info.len() as u32).to_be_bytes());
    out.extend_from_slice(&(u_info.len() as u32).to_be_bytes());
    out.extend_from_slice(&archive_flags.to_be_bytes());
    out.resize(aligned_header_len, 0);
    for bd in &block_datas {
        out.extend_from_slice(bd);
    }
    out.extend_from_slice(c_info);
    debug_assert_eq!(out.len() as u64, total_size);

    std::fs::write(path, out)?;
    Ok(())
}

/// Port of `WriteBundle`. The bundle (AssetBundle object) name comes from
/// `data.bundle_name` — as in C#, callers pass e.g. `"<BundleFileName>
/// .unity3d"` while writing to an unrelated temporary path; the name is
/// independent of `path`'s file name.
pub fn write_bundle(path: &Path, data: &BundleData) -> Result<(), BundleError> {
    write_bundle_named(path, &data.bundle_name, data)
}

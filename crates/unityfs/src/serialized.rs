//! SerializedFile v22 parse/build, ported from `ParseSerializedFile`,
//! `BuildSerializedFile`, `BuildAssetBundleObject`, and
//! `BuildTextAssetObject` in `UnityFsHelper.cs`.
//!
//! The 48-byte header fields are big-endian; the body (type table, object
//! table, object payloads) is little-endian. Alignment is 4 bytes inside
//! objects and the object table, 8 bytes before each object payload in the
//! data section, and 16 bytes for the header/data-offset calculation.

use std::collections::HashMap;

use crate::bundle::{BundleAsset, BundleData, BundleError};

pub(crate) type ReadResult<T> = Result<T, BundleError>;

fn invalid<T>(msg: impl Into<String>) -> ReadResult<T> {
    Err(BundleError::InvalidData(msg.into()))
}

/// Cursor over a byte slice with bounds-checked big/little-endian reads.
/// All malformed-input paths return `BundleError::InvalidData` instead of
/// panicking (the C# version throws index exceptions).
pub(crate) struct Reader<'a> {
    pub buf: &'a [u8],
    pub pos: usize,
}

impl<'a> Reader<'a> {
    pub(crate) fn new(buf: &'a [u8]) -> Self {
        Reader { buf, pos: 0 }
    }

    pub(crate) fn remaining(&self) -> usize {
        self.buf.len().saturating_sub(self.pos)
    }

    pub(crate) fn bytes(&mut self, n: usize) -> ReadResult<&'a [u8]> {
        if self.remaining() < n {
            return invalid(format!(
                "unexpected end of data at {} (need {n} bytes)",
                self.pos
            ));
        }
        let s = &self.buf[self.pos..self.pos + n];
        self.pos += n;
        Ok(s)
    }

    pub(crate) fn skip(&mut self, n: usize) -> ReadResult<()> {
        self.bytes(n)?;
        Ok(())
    }

    pub(crate) fn u8(&mut self) -> ReadResult<u8> {
        Ok(self.bytes(1)?[0])
    }

    pub(crate) fn u16_be(&mut self) -> ReadResult<u16> {
        let b = self.bytes(2)?;
        Ok(u16::from_be_bytes([b[0], b[1]]))
    }

    pub(crate) fn u32_be(&mut self) -> ReadResult<u32> {
        let b = self.bytes(4)?;
        Ok(u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
    }

    pub(crate) fn u64_be(&mut self) -> ReadResult<u64> {
        let hi = self.u32_be()? as u64;
        let lo = self.u32_be()? as u64;
        Ok((hi << 32) | lo)
    }

    pub(crate) fn i16_le(&mut self) -> ReadResult<i16> {
        let b = self.bytes(2)?;
        Ok(i16::from_le_bytes([b[0], b[1]]))
    }

    pub(crate) fn i32_le(&mut self) -> ReadResult<i32> {
        let b = self.bytes(4)?;
        Ok(i32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }

    pub(crate) fn u32_le(&mut self) -> ReadResult<u32> {
        let b = self.bytes(4)?;
        Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }

    pub(crate) fn i64_le(&mut self) -> ReadResult<i64> {
        let lo = self.u32_le()? as u64;
        let hi = self.u32_le()? as u64;
        Ok(((hi << 32) | lo) as i64)
    }

    pub(crate) fn u64_le(&mut self) -> ReadResult<u64> {
        let lo = self.u32_le()? as u64;
        let hi = self.u32_le()? as u64;
        Ok((hi << 32) | lo)
    }

    /// NUL-terminated UTF-8 string (lossy, like `Encoding.UTF8.GetString`).
    /// Reaching EOF without a NUL returns the rest, matching the C# reader.
    pub(crate) fn c_str(&mut self) -> String {
        let start = self.pos;
        while self.pos < self.buf.len() && self.buf[self.pos] != 0 {
            self.pos += 1;
        }
        let s = String::from_utf8_lossy(&self.buf[start..self.pos]).into_owned();
        if self.pos < self.buf.len() {
            self.pos += 1;
        }
        s
    }

    pub(crate) fn align(&mut self, align: usize) {
        self.pos = (self.pos + align - 1) & !(align - 1);
    }

    pub(crate) fn string_bytes(&mut self, nlen: i32) -> ReadResult<String> {
        if nlen < 0 {
            return invalid(format!("negative string length {nlen}"));
        }
        let b = self.bytes(nlen as usize)?;
        Ok(String::from_utf8_lossy(b).into_owned())
    }
}

/// `(len + 3) & ~3` for a non-negative length, as used by the C# reader.
pub(crate) fn aligned_len(len: i32) -> ReadResult<usize> {
    if len < 0 {
        return invalid(format!("negative length {len}"));
    }
    Ok(((len as usize) + 3) & !3)
}

/// Pad `v` with zero bytes until its length is a multiple of `align`
/// (`AlignStream` in the C# source).
pub(crate) fn align_vec(v: &mut Vec<u8>, align: usize) {
    let rem = v.len() % align;
    if rem != 0 {
        v.resize(v.len() + (align - rem), 0);
    }
}

fn write_aligned_string(out: &mut Vec<u8>, text: &str) {
    out.extend_from_slice(&(text.len() as i32).to_le_bytes());
    out.extend_from_slice(text.as_bytes());
    align_vec(out, 4);
}

struct ObjRecord {
    path_id: i64,
    byte_start: u64,
    byte_size: i32,
    type_idx: i32,
}

/// Port of `BuildAssetBundleObject`.
fn build_asset_bundle_object(bundle_name: &str, assets: &[&BundleAsset]) -> Vec<u8> {
    let mut out = Vec::new();
    write_aligned_string(&mut out, bundle_name);

    // m_PreloadTable
    out.extend_from_slice(&(assets.len() as i32).to_le_bytes());
    for i in 0..assets.len() {
        out.extend_from_slice(&0i32.to_le_bytes()); // m_FileID
        out.extend_from_slice(&(2i64 + i as i64).to_le_bytes()); // m_PathID
    }

    // m_Container
    out.extend_from_slice(&(assets.len() as i32).to_le_bytes());
    for (i, a) in assets.iter().enumerate() {
        write_aligned_string(&mut out, &a.container_key);
        out.extend_from_slice(&(i as i32).to_le_bytes()); // preloadIndex
        out.extend_from_slice(&1i32.to_le_bytes()); // preloadSize
        out.extend_from_slice(&0i32.to_le_bytes()); // asset.m_FileID
        out.extend_from_slice(&(2i64 + i as i64).to_le_bytes()); // asset.m_PathID
    }

    out.extend_from_slice(&[0u8; 20]); // m_MainAsset
    out.extend_from_slice(&1u32.to_le_bytes()); // m_RuntimeCompatibility
    write_aligned_string(&mut out, bundle_name); // m_AssetBundleName
    out.extend_from_slice(&0i32.to_le_bytes()); // m_Dependencies
    out.extend_from_slice(&0i32.to_le_bytes()); // m_IsStreamedSceneAssetBundle (+align)
    out.extend_from_slice(&0i32.to_le_bytes()); // m_ExplicitDataLayout
    out.extend_from_slice(&7i32.to_le_bytes()); // m_PathFlags
    out.extend_from_slice(&0i32.to_le_bytes()); // m_SceneHashes
    out
}

/// Port of `BuildTextAssetObject`.
fn build_text_asset_object(name: &str, data: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    write_aligned_string(&mut out, name);
    out.extend_from_slice(&(data.len() as i32).to_le_bytes());
    out.extend_from_slice(data);
    align_vec(&mut out, 4);
    out
}

/// Port of `BuildSerializedFile`. `assets` must already be sorted by
/// container key (the C# `WriteBundle` sorts before calling this).
pub(crate) fn build_serialized_file(
    bundle_name: &str,
    unity_version: &str,
    target_platform: i32,
    type_blob142: &[u8],
    type_blob49: &[u8],
    assets: &[&BundleAsset],
) -> Vec<u8> {
    // 1. Serialize the object payloads first so offsets/sizes are known.
    //    PathId 1 = AssetBundle (typeIndex 0), PathId 2..N+1 = TextAssets (typeIndex 1).
    let ab_blob = build_asset_bundle_object(bundle_name, assets);
    let text_blobs: Vec<Vec<u8>> = assets
        .iter()
        .map(|a| build_text_asset_object(&a.asset_name, &a.data))
        .collect();

    let mut data_section: Vec<u8> = Vec::new();
    let mut records: Vec<ObjRecord> = Vec::with_capacity(1 + assets.len());

    records.push(ObjRecord {
        path_id: 1,
        byte_start: 0,
        byte_size: ab_blob.len() as i32,
        type_idx: 0,
    });
    data_section.extend_from_slice(&ab_blob);

    for (i, tb) in text_blobs.iter().enumerate() {
        align_vec(&mut data_section, 8);
        let start = data_section.len() as u64;
        records.push(ObjRecord {
            path_id: 2 + i as i64,
            byte_start: start,
            byte_size: tb.len() as i32,
            type_idx: 1,
        });
        data_section.extend_from_slice(tb);
    }

    // 2. Metadata section (starts right after the 48-byte header).
    let mut meta: Vec<u8> = Vec::new();
    meta.extend_from_slice(format!("{unity_version}\0").as_bytes());
    meta.extend_from_slice(&target_platform.to_le_bytes());
    meta.push(1); // enableTypeTree
    meta.extend_from_slice(&2i32.to_le_bytes()); // typeCount = 2 ([142, 49])
    meta.extend_from_slice(type_blob142);
    meta.extend_from_slice(type_blob49);

    meta.extend_from_slice(&(records.len() as i32).to_le_bytes());
    for rec in &records {
        // 48 is divisible by 4, so aligning the meta-local position by 4
        // matches aligning the absolute file position.
        align_vec(&mut meta, 4);
        meta.extend_from_slice(&rec.path_id.to_le_bytes());
        meta.extend_from_slice(&rec.byte_start.to_le_bytes());
        meta.extend_from_slice(&rec.byte_size.to_le_bytes());
        meta.extend_from_slice(&rec.type_idx.to_le_bytes());
    }

    meta.extend_from_slice(&0i32.to_le_bytes()); // scriptTypes count
    meta.extend_from_slice(&0i32.to_le_bytes()); // externals count
    meta.extend_from_slice(&0i32.to_le_bytes()); // refTypes count
    meta.push(0); // userInformation ""

    let meta_size = meta.len() as u32;
    let data_offset = ((48 + meta.len()) as u64 + 15) & !15;
    let data_offset = data_offset.max(4096);
    let file_size = data_offset + data_section.len() as u64;

    let mut result = vec![0u8; file_size as usize];
    let mut p = 0usize;
    let mut put = |result: &mut Vec<u8>, bytes: &[u8]| {
        result[p..p + bytes.len()].copy_from_slice(bytes);
        p += bytes.len();
    };
    // 48-byte SerializedFile v22 header (big-endian fields).
    let mut header = Vec::with_capacity(48);
    header.extend_from_slice(&0u32.to_be_bytes()); // metadataSize (obsolete field)
    header.extend_from_slice(&0u32.to_be_bytes()); // fileSize (obsolete field)
    header.extend_from_slice(&22u32.to_be_bytes()); // version
    header.extend_from_slice(&0u32.to_be_bytes()); // dataOffset (obsolete field)
    header.extend_from_slice(&[0u8, 0, 0, 0]); // little-endian body + reserved
    header.extend_from_slice(&meta_size.to_be_bytes());
    header.extend_from_slice(&file_size.to_be_bytes());
    header.extend_from_slice(&data_offset.to_be_bytes());
    header.extend_from_slice(&0u64.to_be_bytes()); // unknown
    put(&mut result, &header);
    debug_assert_eq!(p, 48);

    result[48..48 + meta.len()].copy_from_slice(&meta);
    let doff = data_offset as usize;
    result[doff..doff + data_section.len()].copy_from_slice(&data_section);
    result
}

/// Port of `ParseSerializedFile`.
pub(crate) fn parse_serialized_file(sf: &[u8]) -> ReadResult<BundleData> {
    let mut r = Reader::new(sf);
    let _m_meta = r.u32_be()?;
    let _m_file = r.u32_be()?;
    let m_ver = r.u32_be()?;
    let m_data_off = r.u32_be()?;
    let endian = r.u8()?;
    r.skip(3)?; // endian + 3 reserved

    let data_offset: u64 = if m_ver >= 22 {
        let _meta22 = r.u32_be()?;
        let _file22 = r.u64_be()?;
        let d = r.u64_be()?;
        let _unk = r.u64_be()?;
        d
    } else {
        m_data_off as u64
    };

    if endian != 0 {
        return Err(BundleError::Unsupported(
            "Big-endian SerializedFile is not supported.".to_string(),
        ));
    }

    let unity_ver = r.c_str();
    let target_plat = r.i32_le()?;
    let enable_tt = r.u8()?;
    let type_count = r.i32_le()?;
    if type_count < 0 {
        return invalid(format!("negative type count {type_count}"));
    }

    let mut type_blobs: Vec<Vec<u8>> = Vec::new();
    let mut types: Vec<i32> = Vec::new();
    for _ in 0..type_count {
        let t_start = r.pos;
        let cid = r.i32_le()?;
        let _is_stripped = r.u8()?;
        let _script_idx = r.i16_le()?;
        if cid == 114 {
            r.skip(16)?; // m_ScriptID
        }
        r.skip(16)?; // m_OldTypeHash
        if enable_tt != 0 {
            let n_nodes = r.i32_le()?;
            let str_buf_sz = r.i32_le()?;
            let node_sz: i64 = if m_ver >= 19 { 32 } else { 24 };
            let skip = (n_nodes as i64)
                .checked_mul(node_sz)
                .and_then(|n| n.checked_add(str_buf_sz as i64));
            match skip {
                Some(n) if n >= 0 => r.skip(n as usize)?,
                _ => return invalid("invalid type-tree size in type entry"),
            }
            if m_ver >= 21 {
                let dep_cnt = r.i32_le()?;
                if dep_cnt < 0 {
                    return invalid("negative dependency count in type entry");
                }
                r.skip(dep_cnt as usize * 4)?;
            }
        }
        type_blobs.push(sf[t_start..r.pos].to_vec());
        types.push(cid);
    }

    let obj_count = r.i32_le()?;
    if obj_count < 0 {
        return invalid(format!("negative object count {obj_count}"));
    }
    let mut text_assets: HashMap<i64, BundleAsset> = HashMap::new();
    let mut container_by_path_id: HashMap<i64, String> = HashMap::new();
    let mut order_list: Vec<i64> = Vec::new();
    let mut bundle_name: Option<String> = None;

    let at = |abs: usize, what: &str| -> ReadResult<Reader<'_>> {
        if abs > sf.len() {
            return invalid(format!("{what} offset {abs} out of bounds"));
        }
        Ok(Reader { buf: sf, pos: abs })
    };

    for _ in 0..obj_count {
        r.align(4);
        let path_id = r.i64_le()?;
        let byte_start: u64 = if m_ver >= 22 {
            r.u64_le()?
        } else {
            r.u32_le()? as u64
        };
        let _byte_size = r.i32_le()?;
        let type_idx = r.i32_le()?;
        let cid = *types.get(type_idx as usize).ok_or_else(|| {
            BundleError::InvalidData(format!("type index {type_idx} out of bounds"))
        })?;
        let abs_off_u64 = data_offset.checked_add(byte_start).ok_or_else(|| {
            BundleError::InvalidData("object offset overflow in SerializedFile".into())
        })?;
        let abs_off = usize::try_from(abs_off_u64).map_err(|_| {
            BundleError::InvalidData("object offset out of bounds in SerializedFile".into())
        })?;

        if cid == 49 {
            let mut p = at(abs_off, "TextAsset")?;
            let nlen = p.i32_le()?;
            let name_start = p.pos;
            let name = p.string_bytes(nlen)?;
            p.pos = name_start + aligned_len(nlen)?;
            let dlen = p.i32_le()?;
            if dlen < 0 {
                return invalid(format!("negative TextAsset data length {dlen}"));
            }
            let content = p.bytes(dlen as usize)?.to_vec();
            text_assets.insert(
                path_id,
                BundleAsset {
                    container_key: String::new(),
                    asset_name: name,
                    data: content,
                    path_id,
                },
            );
            order_list.push(path_id);
        } else if cid == 142 {
            let mut p = at(abs_off, "AssetBundle")?;
            let nlen = p.i32_le()?;
            let name_start = p.pos;
            let ab_name = p.string_bytes(nlen)?;
            p.pos = name_start + aligned_len(nlen)?;
            if bundle_name.is_none() {
                bundle_name = Some(ab_name);
            }
            let pre_cnt = p.i32_le()?;
            if pre_cnt < 0 {
                return invalid("negative preload count in AssetBundle object");
            }
            p.skip(pre_cnt as usize * 12)?;
            let cont_cnt = p.i32_le()?;
            if cont_cnt < 0 {
                return invalid("negative container count in AssetBundle object");
            }
            for _ in 0..cont_cnt {
                let klen = p.i32_le()?;
                let key_start = p.pos;
                let key = p.string_bytes(klen)?;
                p.pos = key_start + aligned_len(klen)?;
                p.skip(12)?; // preloadIndex, preloadSize, fileID
                let target_pid = p.i64_le()?;
                container_by_path_id.insert(target_pid, key);
            }
        }
    }

    let mut assets: Vec<BundleAsset> = Vec::with_capacity(order_list.len());
    for pid in &order_list {
        if let Some(mut a) = text_assets.get(pid).cloned() {
            if let Some(ck) = container_by_path_id.get(pid) {
                a.container_key = ck.clone();
            }
            assets.push(a);
        }
    }

    Ok(BundleData {
        bundle_name: bundle_name.unwrap_or_default(),
        unity_version: unity_ver,
        target_platform: target_plat,
        type_blobs,
        assets,
    })
}

//! LZ4 block codec, ported verbatim from `UnityFsHelper.cs` (`Lz4Decompress`
//! / `Lz4Compress`). Output must stay byte-identical to the C# encoder:
//! same hash function, same match search (single hash-table probe, forward
//! extension only, MFLIMIT=12), same extended-length encoding.

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Lz4Error {
    /// Input ended in the middle of a token, literal run, offset, or
    /// extended-length sequence.
    TruncatedInput,
    /// Match offset was zero or pointed before the start of the output.
    InvalidOffset(u16),
}

impl std::fmt::Display for Lz4Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Lz4Error::TruncatedInput => write!(f, "truncated LZ4 input"),
            Lz4Error::InvalidOffset(o) => write!(f, "invalid LZ4 match offset: {o}"),
        }
    }
}

impl std::error::Error for Lz4Error {}

fn read_byte(src: &[u8], ip: &mut usize) -> Result<u8, Lz4Error> {
    let b = *src.get(*ip).ok_or(Lz4Error::TruncatedInput)?;
    *ip += 1;
    Ok(b)
}

fn read_u32_le(src: &[u8], i: usize) -> u32 {
    u32::from_le_bytes([src[i], src[i + 1], src[i + 2], src[i + 3]])
}

fn push_extended_len(dst: &mut Vec<u8>, rem: usize) {
    let mut rem = rem;
    while rem >= 255 {
        dst.push(255);
        rem -= 255;
    }
    dst.push(rem as u8);
}

/// Decompress an LZ4 block. Unlike the C# version there is no expected-size
/// parameter: the output length is inferred from the stream (the C# version
/// trims/pads to the requested size, which only matters for malformed data).
pub fn decompress(src: &[u8]) -> Result<Vec<u8>, Lz4Error> {
    let mut dst: Vec<u8> = Vec::new();
    let mut ip = 0usize;
    let n = src.len();

    while ip < n {
        let token = read_byte(src, &mut ip)?;
        let mut lit_len = (token >> 4) as usize;
        if lit_len == 15 {
            loop {
                let b = read_byte(src, &mut ip)?;
                lit_len += b as usize;
                if b != 255 {
                    break;
                }
            }
        }

        if lit_len > 0 {
            if ip + lit_len > n {
                return Err(Lz4Error::TruncatedInput);
            }
            dst.extend_from_slice(&src[ip..ip + lit_len]);
            ip += lit_len;
        }

        if ip >= n {
            break;
        }

        if ip + 2 > n {
            return Err(Lz4Error::TruncatedInput);
        }
        let offset = u16::from_le_bytes([src[ip], src[ip + 1]]);
        ip += 2;
        if offset == 0 || offset as usize > dst.len() {
            return Err(Lz4Error::InvalidOffset(offset));
        }

        let mut match_len = (token & 0x0F) as usize + 4;
        if (token & 0x0F) == 15 {
            loop {
                let b = read_byte(src, &mut ip)?;
                match_len += b as usize;
                if b != 255 {
                    break;
                }
            }
        }

        let m_pos = dst.len() - offset as usize;
        for k in 0..match_len {
            let b = dst[m_pos + k];
            dst.push(b);
        }
    }

    Ok(dst)
}

fn encode_literals_only(dst: &mut Vec<u8>, src: &[u8]) {
    let len = src.len();
    let token = ((if len >= 15 { 15 } else { len }) << 4) as u8;
    dst.push(token);
    if len >= 15 {
        push_extended_len(dst, len - 15);
    }
    dst.extend_from_slice(src);
}

/// Compress `src` as a raw LZ4 block, byte-identical to `Lz4Compress`.
pub fn compress(src: &[u8]) -> Vec<u8> {
    let src_len = src.len();
    if src_len == 0 {
        return Vec::new();
    }

    // Small inputs cannot be meaningfully compressed due to MFLIMIT=12.
    if src_len < 16 {
        let mut dst = Vec::with_capacity(src_len + 2);
        encode_literals_only(&mut dst, src);
        return dst;
    }

    let mut hash_table = vec![-1i32; 65536];
    let mut dst: Vec<u8> = Vec::with_capacity(src_len + src_len / 255 + 32);
    let mut ip = 0usize;
    let mut anchor = 0usize;
    let mflimit = src_len - 12; // ip <= mflimit while searching
    let last_literals_limit = src_len - 5;

    while ip <= mflimit {
        let seq = read_u32_le(src, ip);
        let h = ((seq.wrapping_mul(2654435761u32) >> 16) & 0xFFFF) as usize;
        let ref_idx = hash_table[h];
        hash_table[h] = ip as i32;

        let offset = ip as i32 - ref_idx;
        if ref_idx < 0 || offset <= 0 || offset > 65535 || read_u32_le(src, ref_idx as usize) != seq
        {
            ip += 1;
            continue;
        }

        // Extend match forward up to lastLiteralsLimit (no backward extension).
        let mut match_start = ref_idx as usize + 4;
        let mut cur = ip + 4;
        while cur < last_literals_limit && src[cur] == src[match_start] {
            cur += 1;
            match_start += 1;
        }
        let match_len = cur - ip; // >= 4

        let lit_len = ip - anchor;
        let token_pos = dst.len();
        dst.push(0);
        let mut token = ((if lit_len >= 15 { 15 } else { lit_len }) << 4) as u8;
        let ml_code = match_len - 4;
        token |= (if ml_code >= 15 { 15 } else { ml_code }) as u8;
        dst[token_pos] = token;

        if lit_len >= 15 {
            push_extended_len(&mut dst, lit_len - 15);
        }
        if lit_len > 0 {
            dst.extend_from_slice(&src[anchor..anchor + lit_len]);
        }

        dst.extend_from_slice(&(offset as u16).to_le_bytes());

        if ml_code >= 15 {
            push_extended_len(&mut dst, ml_code - 15);
        }

        ip = cur;
        anchor = ip;
    }

    // Emit remaining literals.
    let last_lit = src_len - anchor;
    dst.push(((if last_lit >= 15 { 15 } else { last_lit }) << 4) as u8);
    if last_lit >= 15 {
        push_extended_len(&mut dst, last_lit - 15);
    }
    if last_lit > 0 {
        dst.extend_from_slice(&src[anchor..anchor + last_lit]);
    }

    dst
}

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

#[test]
fn lz4_roundtrip_200kb_random() {
    let data = random_bytes(200 * 1024, 0x1234_5678_9ABC_DEF0);
    assert_eq!(decompress(&compress(&data)).unwrap(), data);
    // Compressible text must actually shrink.
    let text = text_bytes(200 * 1024);
    assert!(compress(&text).len() < text.len());
}

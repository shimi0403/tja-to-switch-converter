//! Steam ReadAssets `.bin` decrypt, port of `Decrypt-SteamReadAssetUtf8`
//! (`tja_to_switch.ps1:152-171`).
//!
//! Password and salt are the source's fixed prefixes plus the asset
//! name (file name without extension). Key: PBKDF2-HMAC-SHA256, 7849
//! iterations, 32 bytes. IV: same inputs, 5438 iterations, 16 bytes.
//! Then AES-256-CBC with PKCS7 padding, then GZip decompression, then
//! UTF-8 (lossy, matching .NET `Encoding.UTF8.GetString`).

use std::fmt;
use std::io::Read;

use aes::Aes256;
use cbc::Decryptor;
use cipher::{block_padding::Pkcs7, BlockDecryptMut, KeyIvInit};
use flate2::read::GzDecoder;
use hmac::Hmac;
use pbkdf2::pbkdf2;
use sha2::Sha256;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SteamError {
    /// AES-CBC/PKCS7 decryption failed (wrong name/key, truncated or
    /// non-block-multiple ciphertext, bad padding).
    DecryptFailed,
    /// GZip decompression of the decrypted bytes failed.
    GzipFailed,
}

impl fmt::Display for SteamError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SteamError::DecryptFailed => f.write_str("Steam decrypt failed"),
            SteamError::GzipFailed => f.write_str("Steam GZip decompress failed"),
        }
    }
}

impl std::error::Error for SteamError {}

/// `name` is the asset file name without extension (e.g. `musicinfo`
/// for `musicinfo.bin`), exactly as the PowerShell function derives it.
pub fn decrypt(bytes: &[u8], name: &str) -> Result<String, SteamError> {
    let password = format!("VR32JhGV34nauGMLbNFHvPc5XqAkwjiB_{name}");
    let salt = format!("WQ3hcptFS4XkpugCn3fWA3qcPzSbY6fm_{name}");

    let mut key = [0u8; 32];
    pbkdf2::<Hmac<Sha256>>(password.as_bytes(), salt.as_bytes(), 7849, &mut key)
        .map_err(|_| SteamError::DecryptFailed)?;
    let mut iv = [0u8; 16];
    pbkdf2::<Hmac<Sha256>>(password.as_bytes(), salt.as_bytes(), 5438, &mut iv)
        .map_err(|_| SteamError::DecryptFailed)?;

    let cipher =
        Decryptor::<Aes256>::new_from_slices(&key, &iv).map_err(|_| SteamError::DecryptFailed)?;
    let plain = cipher
        .decrypt_padded_vec_mut::<Pkcs7>(bytes)
        .map_err(|_| SteamError::DecryptFailed)?;

    let mut out = Vec::new();
    GzDecoder::new(&plain[..])
        .read_to_end(&mut out)
        .map_err(|_| SteamError::GzipFailed)?;
    Ok(String::from_utf8_lossy(&out).into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use cipher::BlockEncryptMut;
    use flate2::write::GzEncoder;
    use flate2::Compression;
    use std::io::Write;

    /// Plaintext of the synthetic fixture pinned by the env-gated test
    /// below. File name (without extension) must be `musicinfo`.
    const FIXTURE_TEXT: &str =
        "{\"items\":[{\"id\":\"tja1234abcd\",\"note\":\"synthetic-fixture\"}]}";

    fn encrypt_for_test(plain_text: &str, name: &str) -> Vec<u8> {
        let password = format!("VR32JhGV34nauGMLbNFHvPc5XqAkwjiB_{name}");
        let salt = format!("WQ3hcptFS4XkpugCn3fWA3qcPzSbY6fm_{name}");
        let mut key = [0u8; 32];
        pbkdf2::<Hmac<Sha256>>(password.as_bytes(), salt.as_bytes(), 7849, &mut key).unwrap();
        let mut iv = [0u8; 16];
        pbkdf2::<Hmac<Sha256>>(password.as_bytes(), salt.as_bytes(), 5438, &mut iv).unwrap();

        let mut encoder = GzEncoder::new(Vec::new(), Compression::default());
        encoder.write_all(plain_text.as_bytes()).unwrap();
        let compressed = encoder.finish().unwrap();

        let cipher = cbc::Encryptor::<Aes256>::new_from_slices(&key, &iv).unwrap();
        cipher.encrypt_padded_vec_mut::<Pkcs7>(&compressed)
    }

    #[test]
    fn decrypt_roundtrips_synthetic() {
        let bytes = encrypt_for_test(FIXTURE_TEXT, "musicinfo");
        assert_eq!(decrypt(&bytes, "musicinfo").unwrap(), FIXTURE_TEXT);
    }

    #[test]
    fn decrypt_wrong_name_fails() {
        let bytes = encrypt_for_test(FIXTURE_TEXT, "musicinfo");
        assert!(decrypt(&bytes, "newwordlist").is_err());
    }

    #[test]
    fn decrypt_rejects_malformed() {
        assert!(decrypt(&[], "musicinfo").is_err());
        assert!(decrypt(&[0u8; 15], "musicinfo").is_err());
        assert!(decrypt(&[0u8; 16], "musicinfo").is_err());
    }

    /// Opt-in interoperability check against a fixture produced with
    /// .NET crypto using the exact parameters of
    /// `Decrypt-SteamReadAssetUtf8` (encrypt + GZip, inverse direction;
    /// verified decryptable by the verbatim PowerShell function).
    /// `STEAM_FIXTURE` must point at a `musicinfo.bin` whose plaintext
    /// is `FIXTURE_TEXT`. Skips cleanly when the env var is unset.
    #[test]
    #[ignore = "requires STEAM_FIXTURE env var"]
    fn decrypt_steam_fixture() {
        let Some(path) = std::env::var_os("STEAM_FIXTURE") else {
            eprintln!("STEAM_FIXTURE unset; skipping");
            return;
        };
        let path = std::path::PathBuf::from(path);
        let name = path
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        let bytes = std::fs::read(&path).expect("read STEAM_FIXTURE");
        assert_eq!(decrypt(&bytes, &name).unwrap(), FIXTURE_TEXT);
    }
}

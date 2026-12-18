//! Local encrypted credential vault for per-peer macOS lock-screen passwords.
//!
//! - Windows: DPAPI (`CryptProtectData` / `CryptUnprotectData`) with per-peer
//!   application entropy, persisted as Base64 lines in `mac-unlock.vault` via
//!   atomic file replacement.
//! - macOS: Keychain generic password (`security-framework`) under service
//!   `"com.remote-control.mac-unlock"` and account `peer_id`.
//! - Other platforms: unsupported fallback returning `false` / `Ok(None)`.
//!
//! Plaintext passwords and their lengths are never logged.

#![allow(dead_code)]

use std::collections::BTreeMap;
#[cfg(any(windows, test))]
use std::path::{Path, PathBuf};

use anyhow::{Result, anyhow, ensure};
use zeroize::Zeroizing;

#[cfg(target_os = "macos")]
const KEYCHAIN_SERVICE: &str = "com.remote-control.mac-unlock";

#[cfg(any(windows, test))]
const VAULT_FILE_NAME: &str = "mac-unlock.vault";

#[cfg(windows)]
const DPAPI_ENTROPY_PREFIX: &[u8] = b"remote-control:mac-unlock:v1:";

/// Whether this platform supports storing encrypted lock-screen credentials.
pub fn supported() -> bool {
    cfg!(any(windows, target_os = "macos"))
}

fn validate_peer_id(peer_id: &str) -> Result<()> {
    ensure!(!peer_id.is_empty(), "peer_id must not be empty");
    ensure!(!peer_id.starts_with('#'), "peer_id must not start with '#'");
    ensure!(
        !peer_id.chars().any(|c| c.is_control() || c == '\t'),
        "peer_id contains invalid characters"
    );
    Ok(())
}

#[cfg(any(windows, test))]
fn vault_path() -> PathBuf {
    crate::store::data_dir(&crate::net::default_key_path()).join(VAULT_FILE_NAME)
}

/// Parses a `mac-unlock.vault` file (`peer_id\tbase64` per line).
/// Malformed lines are ignored so one corrupted line does not break other peers.
fn parse_vault_entries(text: &str) -> BTreeMap<String, Vec<u8>> {
    let mut entries = BTreeMap::new();
    for line in text.lines() {
        let trimmed = line.trim_end_matches(['\r', '\n']);
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let mut parts = trimmed.split('\t');
        let Some(peer) = parts.next() else { continue };
        let Some(b64) = parts.next() else { continue };
        if parts.next().is_some() {
            continue;
        }
        if validate_peer_id(peer).is_err() || b64.is_empty() {
            continue;
        }
        if let Ok(bytes) = decode_base64(b64)
            && !bytes.is_empty()
        {
            entries.insert(peer.to_string(), bytes);
        }
    }
    entries
}

fn format_vault_entries(entries: &BTreeMap<String, Vec<u8>>) -> String {
    let mut out = String::new();
    for (peer, cipher) in entries {
        if validate_peer_id(peer).is_ok() && !cipher.is_empty() {
            out.push_str(peer);
            out.push('\t');
            out.push_str(&encode_base64(cipher));
            out.push('\n');
        }
    }
    out
}

#[cfg(any(windows, test))]
fn read_cipher_from_file(path: &Path, peer_id: &str) -> Result<Option<Vec<u8>>> {
    validate_peer_id(peer_id)?;
    let text = match std::fs::read_to_string(path) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e.into()),
    };
    Ok(parse_vault_entries(&text).remove(peer_id))
}

#[cfg(any(windows, test))]
fn write_cipher_to_file(path: &Path, peer_id: &str, cipher: &[u8]) -> Result<()> {
    validate_peer_id(peer_id)?;
    ensure!(!cipher.is_empty(), "ciphertext must not be empty");
    crate::store::update_locked(path, |current| {
        let mut entries = current.map(parse_vault_entries).unwrap_or_default();
        entries.insert(peer_id.to_string(), cipher.to_vec());
        Some(format_vault_entries(&entries).into_bytes())
    })
}

#[cfg(any(windows, test))]
fn remove_cipher_from_file(path: &Path, peer_id: &str) -> Result<()> {
    validate_peer_id(peer_id)?;
    if !path.exists() {
        return Ok(());
    }
    crate::store::update_locked(path, |current| {
        let Some(text) = current else { return None };
        let mut entries = parse_vault_entries(text);
        if entries.remove(peer_id).is_none() {
            return None;
        }
        Some(format_vault_entries(&entries).into_bytes())
    })
}

// ---- Standard RFC 4648 Base64 (self-contained, no extra crate dependency)

const B64_TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

fn encode_base64(input: &[u8]) -> String {
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let b0 = chunk[0];
        let b1 = chunk.get(1).copied().unwrap_or(0);
        let b2 = chunk.get(2).copied().unwrap_or(0);
        let n = ((b0 as u32) << 16) | ((b1 as u32) << 8) | (b2 as u32);
        out.push(B64_TABLE[((n >> 18) & 0x3F) as usize] as char);
        out.push(B64_TABLE[((n >> 12) & 0x3F) as usize] as char);
        if chunk.len() > 1 {
            out.push(B64_TABLE[((n >> 6) & 0x3F) as usize] as char);
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(B64_TABLE[(n & 0x3F) as usize] as char);
        } else {
            out.push('=');
        }
    }
    out
}

fn decode_base64(input: &str) -> Result<Vec<u8>> {
    let bytes = input.as_bytes();
    ensure!(bytes.len() % 4 == 0, "invalid base64 length");
    let mut out = Vec::with_capacity((bytes.len() / 4) * 3);
    let val = |b: u8| -> Result<u8> {
        match b {
            b'A'..=b'Z' => Ok(b - b'A'),
            b'a'..=b'z' => Ok(b - b'a' + 26),
            b'0'..=b'9' => Ok(b - b'0' + 52),
            b'+' => Ok(62),
            b'/' => Ok(63),
            _ => Err(anyhow!("invalid base64 byte")),
        }
    };
    let num_chunks = bytes.len() / 4;
    for (idx, chunk) in bytes.chunks_exact(4).enumerate() {
        let is_last = idx + 1 == num_chunks;
        let a = val(chunk[0])?;
        let b = val(chunk[1])?;
        if chunk[2] == b'=' {
            ensure!(is_last && chunk[3] == b'=', "invalid base64 padding");
            ensure!(b & 0x0F == 0, "non-zero base64 padding bits");
            out.push((a << 2) | (b >> 4));
        } else if chunk[3] == b'=' {
            ensure!(is_last, "invalid base64 padding");
            let c = val(chunk[2])?;
            ensure!(c & 0x03 == 0, "non-zero base64 padding bits");
            out.push((a << 2) | (b >> 4));
            out.push((b << 4) | (c >> 2));
        } else {
            let c = val(chunk[2])?;
            let d = val(chunk[3])?;
            out.push((a << 2) | (b >> 4));
            out.push((b << 4) | (c >> 2));
            out.push((c << 6) | d);
        }
    }
    Ok(out)
}

// ---- Platform backends

#[cfg(windows)]
mod platform {
    use super::*;
    use windows::{
        Win32::{
            Foundation::{HLOCAL, LocalFree},
            Security::Cryptography::{
                CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData,
            },
        },
        core::PCWSTR,
    };
    use zeroize::Zeroize;

    fn entropy_for(peer_id: &str) -> Vec<u8> {
        let mut buf = Vec::with_capacity(DPAPI_ENTROPY_PREFIX.len() + peer_id.len());
        buf.extend_from_slice(DPAPI_ENTROPY_PREFIX);
        buf.extend_from_slice(peer_id.as_bytes());
        buf
    }

    pub(super) fn protect(peer_id: &str, plaintext: &[u8]) -> Result<Vec<u8>> {
        let mut entropy = entropy_for(peer_id);
        let in_blob = CRYPT_INTEGER_BLOB {
            cbData: u32::try_from(plaintext.len()).map_err(|_| anyhow!("credential too large"))?,
            pbData: plaintext.as_ptr() as *mut u8,
        };
        let entropy_blob = CRYPT_INTEGER_BLOB {
            cbData: u32::try_from(entropy.len()).map_err(|_| anyhow!("entropy too large"))?,
            pbData: entropy.as_mut_ptr(),
        };
        let mut out_blob = CRYPT_INTEGER_BLOB::default();
        unsafe {
            CryptProtectData(
                &in_blob,
                PCWSTR::null(),
                Some(&entropy_blob),
                None,
                None,
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut out_blob,
            )
            .map_err(|e| anyhow!("DPAPI protect failed: {e}"))?;
        }
        let cipher = if out_blob.pbData.is_null() || out_blob.cbData == 0 {
            Vec::new()
        } else {
            let slice = unsafe { std::slice::from_raw_parts(out_blob.pbData, out_blob.cbData as usize) };
            let v = slice.to_vec();
            unsafe {
                let _ = LocalFree(Some(HLOCAL(out_blob.pbData.cast())));
            }
            v
        };
        ensure!(!cipher.is_empty(), "DPAPI produced empty ciphertext");
        Ok(cipher)
    }

    pub(super) fn unprotect(peer_id: &str, cipher: &[u8]) -> Result<Zeroizing<String>> {
        let mut entropy = entropy_for(peer_id);
        let in_blob = CRYPT_INTEGER_BLOB {
            cbData: u32::try_from(cipher.len()).map_err(|_| anyhow!("ciphertext too large"))?,
            pbData: cipher.as_ptr() as *mut u8,
        };
        let entropy_blob = CRYPT_INTEGER_BLOB {
            cbData: u32::try_from(entropy.len()).map_err(|_| anyhow!("entropy too large"))?,
            pbData: entropy.as_mut_ptr(),
        };
        let mut out_blob = CRYPT_INTEGER_BLOB::default();
        unsafe {
            CryptUnprotectData(
                &in_blob,
                None,
                Some(&entropy_blob),
                None,
                None,
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut out_blob,
            )
            .map_err(|e| anyhow!("DPAPI unprotect failed: {e}"))?;
        }
        let plain_bytes = if out_blob.pbData.is_null() || out_blob.cbData == 0 {
            Zeroizing::new(Vec::new())
        } else {
            let slice = unsafe { std::slice::from_raw_parts_mut(out_blob.pbData, out_blob.cbData as usize) };
            let copied = Zeroizing::new(slice.to_vec());
            // Zeroize the DPAPI-allocated buffer before returning it to the OS heap.
            slice.zeroize();
            unsafe {
                let _ = LocalFree(Some(HLOCAL(out_blob.pbData.cast())));
            }
            copied
        };
        let s = match String::from_utf8(plain_bytes.to_vec()) {
            Ok(s) => Zeroizing::new(s),
            Err(e) => {
                let mut raw = e.into_bytes();
                raw.zeroize();
                return Err(anyhow!("decrypted credential is not valid UTF-8"));
            }
        };
        Ok(s)
    }

    pub(super) fn has_password(peer_id: &str) -> bool {
        read_cipher_from_file(&vault_path(), peer_id).ok().flatten().is_some()
    }

    pub(super) fn get_password(peer_id: &str) -> Result<Option<Zeroizing<String>>> {
        let Some(cipher) = read_cipher_from_file(&vault_path(), peer_id)? else {
            return Ok(None);
        };
        unprotect(peer_id, &cipher).map(Some)
    }

    pub(super) fn set_password(peer_id: &str, password: &str) -> Result<()> {
        validate_peer_id(peer_id)?;
        ensure!(!password.is_empty(), "password must not be empty");
        let cipher = protect(peer_id, password.as_bytes())?;
        write_cipher_to_file(&vault_path(), peer_id, &cipher)
    }

    pub(super) fn clear_password(peer_id: &str) -> Result<()> {
        remove_cipher_from_file(&vault_path(), peer_id)
    }
}

#[cfg(target_os = "macos")]
mod platform {
    use super::*;
    use std::ffi::c_void;
    use security_framework::passwords::{
        PasswordOptions, delete_generic_password_options, generic_password,
    };
    use zeroize::Zeroize;

    const ERR_SEC_SUCCESS: i32 = 0;
    const ERR_SEC_DUPLICATE_ITEM: i32 = -25299;
    const ERR_SEC_ITEM_NOT_FOUND: i32 = -25300;
    const K_CF_STRING_ENCODING_UTF8: u32 = 0x0800_0100;

    #[link(name = "CoreFoundation", kind = "framework")]
    unsafe extern "C" {
        static kCFAllocatorDefault: *const c_void;
        static kCFBooleanFalse: *const c_void;
        static kCFTypeDictionaryKeyCallBacks: c_void;
        static kCFTypeDictionaryValueCallBacks: c_void;

        fn CFDictionaryCreate(
            allocator: *const c_void,
            keys: *const *const c_void,
            values: *const *const c_void,
            num_values: isize,
            key_callbacks: *const c_void,
            value_callbacks: *const c_void,
        ) -> *const c_void;
        fn CFStringCreateWithBytes(
            alloc: *const c_void,
            bytes: *const u8,
            num_bytes: isize,
            encoding: u32,
            is_external_representation: bool,
        ) -> *const c_void;
        fn CFDataCreate(allocator: *const c_void, bytes: *const u8, length: isize) -> *const c_void;
        fn CFRelease(cf: *const c_void);
    }

    #[link(name = "Security", kind = "framework")]
    unsafe extern "C" {
        static kSecClass: *const c_void;
        static kSecClassGenericPassword: *const c_void;
        static kSecAttrService: *const c_void;
        static kSecAttrAccount: *const c_void;
        static kSecAttrAccessible: *const c_void;
        static kSecAttrAccessibleWhenUnlockedThisDeviceOnly: *const c_void;
        static kSecAttrSynchronizable: *const c_void;
        static kSecValueData: *const c_void;

        fn SecItemAdd(attributes: *const c_void, result: *mut *const c_void) -> i32;
        fn SecItemUpdate(query: *const c_void, attributes_to_update: *const c_void) -> i32;
    }

    struct CfOwned(*const c_void);

    impl CfOwned {
        fn new(ptr: *const c_void) -> Result<Self> {
            ensure!(!ptr.is_null(), "CoreFoundation allocation failed");
            Ok(Self(ptr))
        }

        fn as_ptr(&self) -> *const c_void {
            self.0
        }
    }

    impl Drop for CfOwned {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe { CFRelease(self.0) };
            }
        }
    }

    fn cf_string(s: &str) -> Result<CfOwned> {
        let len = isize::try_from(s.len()).map_err(|_| anyhow!("string too large"))?;
        CfOwned::new(unsafe {
            CFStringCreateWithBytes(
                kCFAllocatorDefault,
                s.as_ptr(),
                len,
                K_CF_STRING_ENCODING_UTF8,
                false,
            )
        })
    }

    fn cf_data(bytes: &[u8]) -> Result<CfOwned> {
        let len = isize::try_from(bytes.len()).map_err(|_| anyhow!("credential too large"))?;
        CfOwned::new(unsafe { CFDataCreate(kCFAllocatorDefault, bytes.as_ptr(), len) })
    }

    fn cf_dict(keys: &[*const c_void], values: &[*const c_void]) -> Result<CfOwned> {
        debug_assert_eq!(keys.len(), values.len());
        CfOwned::new(unsafe {
            CFDictionaryCreate(
                kCFAllocatorDefault,
                keys.as_ptr(),
                values.as_ptr(),
                keys.len() as isize,
                &kCFTypeDictionaryKeyCallBacks as *const c_void,
                &kCFTypeDictionaryValueCallBacks as *const c_void,
            )
        })
    }

    fn local_password_options(peer_id: &str) -> PasswordOptions {
        let mut opts = PasswordOptions::new_generic_password(KEYCHAIN_SERVICE, peer_id);
        opts.set_access_synchronized(Some(false));
        opts
    }

    fn is_not_found(err: &security_framework::base::Error) -> bool {
        err.code() == ERR_SEC_ITEM_NOT_FOUND
    }

    pub(super) fn has_password(peer_id: &str) -> bool {
        if validate_peer_id(peer_id).is_err() {
            return false;
        }
        match generic_password(local_password_options(peer_id)) {
            Ok(mut bytes) => {
                bytes.zeroize();
                true
            }
            Err(_) => false,
        }
    }

    pub(super) fn get_password(peer_id: &str) -> Result<Option<Zeroizing<String>>> {
        validate_peer_id(peer_id)?;
        match generic_password(local_password_options(peer_id)) {
            Ok(bytes) => {
                let bytes = Zeroizing::new(bytes);
                let s = match String::from_utf8(bytes.to_vec()) {
                    Ok(s) => Zeroizing::new(s),
                    Err(e) => {
                        let mut raw = e.into_bytes();
                        raw.zeroize();
                        return Err(anyhow!("keychain credential is not valid UTF-8"));
                    }
                };
                Ok(Some(s))
            }
            Err(e) if is_not_found(&e) => Ok(None),
            Err(e) => Err(anyhow!("keychain read failed: {e}")),
        }
    }

    pub(super) fn set_password(peer_id: &str, password: &str) -> Result<()> {
        validate_peer_id(peer_id)?;
        ensure!(!password.is_empty(), "password must not be empty");
        let service_cf = cf_string(KEYCHAIN_SERVICE)?;
        let account_cf = cf_string(peer_id)?;
        let data_cf = cf_data(password.as_bytes())?;

        // Explicitly bind the Keychain entry to this device only when unlocked and
        // disable iCloud Keychain sync so stored credentials never leave this Mac.
        let add_keys = unsafe {
            [
                kSecClass,
                kSecAttrService,
                kSecAttrAccount,
                kSecAttrAccessible,
                kSecAttrSynchronizable,
                kSecValueData,
            ]
        };
        let add_vals = unsafe {
            [
                kSecClassGenericPassword,
                service_cf.as_ptr(),
                account_cf.as_ptr(),
                kSecAttrAccessibleWhenUnlockedThisDeviceOnly,
                kCFBooleanFalse,
                data_cf.as_ptr(),
            ]
        };
        let add_dict = cf_dict(&add_keys, &add_vals)?;
        let mut status = unsafe { SecItemAdd(add_dict.as_ptr(), std::ptr::null_mut()) };
        if status == ERR_SEC_DUPLICATE_ITEM {
            let query_keys = unsafe {
                [
                    kSecClass,
                    kSecAttrService,
                    kSecAttrAccount,
                    kSecAttrSynchronizable,
                ]
            };
            let query_vals = unsafe {
                [
                    kSecClassGenericPassword,
                    service_cf.as_ptr(),
                    account_cf.as_ptr(),
                    kCFBooleanFalse,
                ]
            };
            let update_keys = unsafe { [kSecValueData, kSecAttrAccessible] };
            let update_vals = unsafe {
                [
                    data_cf.as_ptr(),
                    kSecAttrAccessibleWhenUnlockedThisDeviceOnly,
                ]
            };
            let query_dict = cf_dict(&query_keys, &query_vals)?;
            let update_dict = cf_dict(&update_keys, &update_vals)?;
            status = unsafe { SecItemUpdate(query_dict.as_ptr(), update_dict.as_ptr()) };
        }
        if status != ERR_SEC_SUCCESS {
            return Err(anyhow!("keychain write failed: OSStatus {status}"));
        }
        Ok(())
    }

    pub(super) fn clear_password(peer_id: &str) -> Result<()> {
        validate_peer_id(peer_id)?;
        match delete_generic_password_options(local_password_options(peer_id)) {
            Ok(()) => Ok(()),
            Err(e) if is_not_found(&e) => Ok(()),
            Err(e) => Err(anyhow!("keychain delete failed: {e}")),
        }
    }
}

#[cfg(not(any(windows, target_os = "macos")))]
mod platform {
    use super::*;

    pub(super) fn has_password(_peer_id: &str) -> bool {
        false
    }

    pub(super) fn get_password(_peer_id: &str) -> Result<Option<Zeroizing<String>>> {
        Ok(None)
    }

    pub(super) fn set_password(_peer_id: &str, _password: &str) -> Result<()> {
        Err(anyhow!("credential vault is not supported on this platform"))
    }

    pub(super) fn clear_password(_peer_id: &str) -> Result<()> {
        Ok(())
    }
}

/// Returns whether a saved lock-screen password exists for `peer_id`.
pub fn has_password(peer_id: &str) -> bool {
    platform::has_password(peer_id)
}

/// Retrieves the saved lock-screen password for `peer_id`, if any.
pub fn get_password(peer_id: &str) -> Result<Option<Zeroizing<String>>> {
    platform::get_password(peer_id)
}

/// Encrypts and stores the lock-screen password for `peer_id`.
pub fn set_password(peer_id: &str, password: &str) -> Result<()> {
    platform::set_password(peer_id, password)
}

/// Removes any saved lock-screen password for `peer_id`.
pub fn clear_password(peer_id: &str) -> Result<()> {
    platform::clear_password(peer_id)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_vault_path(tag: &str) -> PathBuf {
        let mut p = std::env::temp_dir();
        p.push(format!("rc-vault-test-{}-{}.vault", std::process::id(), tag));
        let _ = std::fs::remove_file(&p);
        let _ = std::fs::remove_file(p.with_file_name(format!(
            ".{}.lock",
            p.file_name().unwrap().to_str().unwrap()
        )));
        p
    }

    #[test]
    fn base64_round_trip_and_rejects_tampered() {
        for sample in [
            b"".as_slice(),
            b"a",
            b"ab",
            b"abc",
            b"abcd",
            b"\x00\x01\x02\xfe\xff",
            b"remote-control DPAPI blob payload 1234567890",
        ] {
            let encoded = encode_base64(sample);
            let decoded = decode_base64(&encoded).unwrap();
            assert_eq!(decoded, sample);
        }
        assert!(decode_base64("abc").is_err(), "bad length");
        assert!(decode_base64("ab$d").is_err(), "illegal char");
        assert!(decode_base64("AA=A").is_err(), "mid padding");
        assert!(decode_base64("AB==").is_err(), "non-zero trailing bits");
    }

    #[test]
    fn vault_file_round_trip_and_malformed_lines() {
        let raw = "\
# comment line

peer-a\tAQIDBA==
malformed-no-tab
\tAQID
peer-empty-val\t
peer-bad-b64\t!!!notbase64!!!
peer-extra\tAQID\textra
peer-b\t/v8=
";
        let parsed = parse_vault_entries(raw);
        assert_eq!(parsed.len(), 2);
        assert_eq!(parsed.get("peer-a").map(Vec::as_slice), Some([1u8, 2, 3, 4].as_slice()));
        assert_eq!(parsed.get("peer-b").map(Vec::as_slice), Some([0xfe, 0xff].as_slice()));

        let serialized = format_vault_entries(&parsed);
        let reparsed = parse_vault_entries(&serialized);
        assert_eq!(reparsed, parsed);
    }

    #[test]
    fn vault_file_upsert_and_remove_preserves_other_peers() {
        let path = temp_vault_path("upsert");
        write_cipher_to_file(&path, "peer-1", b"cipher-one").unwrap();
        write_cipher_to_file(&path, "peer-2", b"cipher-two").unwrap();
        assert_eq!(read_cipher_from_file(&path, "peer-1").unwrap(), Some(b"cipher-one".to_vec()));
        assert_eq!(read_cipher_from_file(&path, "peer-2").unwrap(), Some(b"cipher-two".to_vec()));

        // Overwrite peer-1 without disturbing peer-2.
        write_cipher_to_file(&path, "peer-1", b"cipher-one-v2").unwrap();
        assert_eq!(read_cipher_from_file(&path, "peer-1").unwrap(), Some(b"cipher-one-v2".to_vec()));
        assert_eq!(read_cipher_from_file(&path, "peer-2").unwrap(), Some(b"cipher-two".to_vec()));

        // Remove peer-1; peer-2 stays intact.
        remove_cipher_from_file(&path, "peer-1").unwrap();
        assert_eq!(read_cipher_from_file(&path, "peer-1").unwrap(), None);
        assert_eq!(read_cipher_from_file(&path, "peer-2").unwrap(), Some(b"cipher-two".to_vec()));

        // Removing missing peer is a no-op.
        remove_cipher_from_file(&path, "peer-missing").unwrap();

        // Reject invalid peer_id containing tabs/newlines or leading comment '#'.
        assert!(write_cipher_to_file(&path, "bad\tpeer", b"x").is_err());
        assert!(write_cipher_to_file(&path, "bad\npeer", b"x").is_err());
        assert!(write_cipher_to_file(&path, "#comment-peer", b"x").is_err());
        assert!(write_cipher_to_file(&path, "", b"x").is_err());
        assert!(validate_peer_id("#abc").is_err());
        assert!(validate_peer_id("peer#mid").is_ok());

        let _ = std::fs::remove_file(&path);
        let _ = std::fs::remove_file(path.with_file_name(format!(
            ".{}.lock",
            path.file_name().unwrap().to_str().unwrap()
        )));
    }

    #[cfg(not(any(windows, target_os = "macos")))]
    #[test]
    fn unsupported_platform_fallback_behavior() {
        assert!(!supported());
        assert!(!has_password("peer-linux"));
        assert!(get_password("peer-linux").unwrap().is_none());
        assert!(set_password("peer-linux", "secret").is_err());
        assert!(clear_password("peer-linux").is_ok());
    }

    #[cfg(windows)]
    #[test]
    fn windows_dpapi_round_trip_and_wrong_peer_rejected() {
        assert!(supported());
        let cipher = platform::protect("peer-win-1", b"my-lock-pass").unwrap();
        assert_ne!(cipher, b"my-lock-pass");
        let plain = platform::unprotect("peer-win-1", &cipher).unwrap();
        assert_eq!(plain.as_str(), "my-lock-pass");
        assert!(platform::unprotect("peer-win-other", &cipher).is_err());
        let mut tampered = cipher.clone();
        tampered[0] ^= 0xFF;
        assert!(platform::unprotect("peer-win-1", &tampered).is_err());
    }
}

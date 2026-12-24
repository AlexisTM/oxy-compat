// SPDX-License-Identifier: GPL-3.0-only
// SPDX-FileCopyrightText: 2026 Alexis Paques
// SPDX-FileCopyrightText: 2006-2026 Oracle and/or its affiliates

//! VirtualBox's key store and the sealed `<MachineEncrypted>` block.
//!
//! Key store (252 bytes, little endian, base64 in the settings): magic
//! `ENCS`, version 0x0200, cipher and key derivation names (32 bytes each,
//! NUL padded), key size, a PBKDF2 digest of the data key with its salt and
//! iteration count, the PBKDF2 salt and iteration count of the key that
//! wraps the data key, and the wrapped data key itself. The wrapping key is
//! PBKDF2 of the password (32 bytes for the 128-bit ciphers, 64 for the
//! 256-bit ones) and wraps the data key with AES-XTS under a zero tweak.
//!
//! A sealed settings block is AES-GCM with the data key: a 12-byte IV, the
//! 16-byte tag, then the ciphertext, with the machine UUID in its in-memory
//! (mixed endian) layout as associated data.

use openssl::hash::MessageDigest;
use openssl::symm::{Cipher, Crypter, Mode, decrypt_aead, encrypt_aead};

use crate::error::{Error, Result};

const MAGIC: u32 = 0x454e_4353;
const VERSION: u16 = 0x0200;
const SIZE: usize = 252;
const ITERATIONS_MIN: u32 = 20_000;
/// The cipher VirtualBox seals settings with.
pub const SETTINGS_CIPHER: &str = "AES-GCM256";

fn crypt_err(m: impl Into<String>) -> Error {
    Error::Crypt(m.into())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyStore {
    pub cipher: String,
    pub key_deriv: String,
    pub key_size: u32,
    pub dek_digest: [u8; 32],
    pub dek_digest_size: u32,
    pub dek_digest_salt: [u8; 32],
    pub dek_digest_iterations: u32,
    pub dek_salt: [u8; 32],
    pub dek_iterations: u32,
    pub dek_enc_size: u32,
    pub dek_enc: [u8; 64],
}

fn cstr(b: &[u8]) -> String {
    let end = b.iter().position(|c| *c == 0).unwrap_or(b.len());
    String::from_utf8_lossy(&b[..end]).into_owned()
}

fn u32_at(b: &[u8], o: usize) -> u32 {
    u32::from_le_bytes(b[o..o + 4].try_into().expect("4 bytes"))
}

fn arr<const N: usize>(b: &[u8], o: usize) -> [u8; N] {
    b[o..o + N].try_into().expect("slice length")
}

pub fn base64_encode(b: &[u8]) -> String {
    openssl::base64::encode_block(b)
}

pub fn base64_decode(s: &str) -> Result<Vec<u8>> {
    let t: String = s.chars().filter(|c| !c.is_whitespace()).collect();
    openssl::base64::decode_block(&t).map_err(|_| crypt_err("invalid base64"))
}

impl KeyStore {
    pub fn decode(enc: &str) -> Result<KeyStore> {
        let b = base64_decode(enc)?;
        if b.len() < SIZE {
            return Err(crypt_err("the key store is too short"));
        }
        if u32_at(&b, 0) != MAGIC || u16::from_le_bytes([b[4], b[5]]) != VERSION {
            return Err(crypt_err("the key store has an unknown format"));
        }
        let k = KeyStore {
            cipher: cstr(&b[8..40]),
            key_deriv: cstr(&b[40..72]),
            key_size: u32_at(&b, 72),
            dek_digest: arr(&b, 76),
            dek_digest_size: u32_at(&b, 108),
            dek_digest_salt: arr(&b, 112),
            dek_digest_iterations: u32_at(&b, 144),
            dek_salt: arr(&b, 148),
            dek_iterations: u32_at(&b, 180),
            dek_enc_size: u32_at(&b, 184),
            dek_enc: arr(&b, 188),
        };
        if k.key_size > 1 << 20 || k.dek_digest_size > 32 || k.dek_enc_size > 64 {
            return Err(crypt_err("the key store is damaged"));
        }
        Ok(k)
    }

    pub fn encode(&self) -> String {
        let mut b = vec![0u8; SIZE];
        b[0..4].copy_from_slice(&MAGIC.to_le_bytes());
        b[4..6].copy_from_slice(&VERSION.to_le_bytes());
        let n = self.cipher.len().min(31);
        b[8..8 + n].copy_from_slice(&self.cipher.as_bytes()[..n]);
        let n = self.key_deriv.len().min(31);
        b[40..40 + n].copy_from_slice(&self.key_deriv.as_bytes()[..n]);
        b[72..76].copy_from_slice(&self.key_size.to_le_bytes());
        b[76..108].copy_from_slice(&self.dek_digest);
        b[108..112].copy_from_slice(&self.dek_digest_size.to_le_bytes());
        b[112..144].copy_from_slice(&self.dek_digest_salt);
        b[144..148].copy_from_slice(&self.dek_digest_iterations.to_le_bytes());
        b[148..180].copy_from_slice(&self.dek_salt);
        b[180..184].copy_from_slice(&self.dek_iterations.to_le_bytes());
        b[184..188].copy_from_slice(&self.dek_enc_size.to_le_bytes());
        b[188..252].copy_from_slice(&self.dek_enc);
        base64_encode(&b)
    }

    fn digest(&self) -> Result<MessageDigest> {
        match self.key_deriv.as_str() {
            "PBKDF2-SHA1" => Ok(MessageDigest::sha1()),
            "PBKDF2-SHA256" => Ok(MessageDigest::sha256()),
            "PBKDF2-SHA512" => Ok(MessageDigest::sha512()),
            k => Err(crypt_err(format!("unknown key derivation '{k}'"))),
        }
    }

    /// AES-XTS cipher that wraps the data key, and the wrapping key size.
    fn wrap_cipher(&self) -> Result<(Cipher, usize)> {
        match self.cipher.as_str() {
            "AES-XTS128-PLAIN64" | "AES-GCM128" | "AES-CTR128" => Ok((Cipher::aes_128_xts(), 32)),
            "AES-XTS256-PLAIN64" | "AES-GCM256" | "AES-CTR256" => Ok((Cipher::aes_256_xts(), 64)),
            c => Err(crypt_err(format!("unknown cipher '{c}'"))),
        }
    }

    fn wrapping_key(&self, password: &str) -> Result<Vec<u8>> {
        let (_, n) = self.wrap_cipher()?;
        let mut k = vec![0u8; n];
        openssl::pkcs5::pbkdf2_hmac(password.as_bytes(), &self.dek_salt, self.dek_iterations as usize, self.digest()?, &mut k)
            .map_err(|e| crypt_err(e.to_string()))?;
        Ok(k)
    }

    fn dek_digest_of(&self, dek: &[u8]) -> Result<Vec<u8>> {
        let mut d = vec![0u8; self.dek_digest_size as usize];
        openssl::pkcs5::pbkdf2_hmac(dek, &self.dek_digest_salt, self.dek_digest_iterations as usize, self.digest()?, &mut d)
            .map_err(|e| crypt_err(e.to_string()))?;
        Ok(d)
    }

    /// The data key, when `password` opens the store.
    pub fn unlock(&self, password: &str) -> Result<Vec<u8>> {
        let (c, _) = self.wrap_cipher()?;
        let key = self.wrapping_key(password)?;
        let dek = xts(c, Mode::Decrypt, &key, &self.dek_enc[..self.dek_enc_size as usize])?;
        let dek = dek[..self.key_size as usize].to_vec();
        if self.dek_digest_of(&dek)? != self.dek_digest[..self.dek_digest_size as usize] {
            return Err(Error::PasswordIncorrect { uuid: String::new() });
        }
        Ok(dek)
    }

    /// A key store holding `dek` for `cipher`, opened by `password`.
    pub fn create(password: &str, dek: &[u8], cipher: &str) -> Result<KeyStore> {
        if password.is_empty() {
            return Err(crypt_err("the password must not be empty"));
        }
        let mut k = KeyStore {
            cipher: cipher.to_string(),
            key_deriv: "PBKDF2-SHA256".into(),
            key_size: dek.len() as u32,
            dek_digest: [0; 32],
            dek_digest_size: 32,
            dek_digest_salt: random(),
            dek_digest_iterations: ITERATIONS_MIN,
            dek_salt: random(),
            dek_iterations: ITERATIONS_MIN,
            dek_enc_size: 0,
            dek_enc: [0; 64],
        };
        let d = k.dek_digest_of(dek)?;
        k.dek_digest[..d.len()].copy_from_slice(&d);
        let (c, _) = k.wrap_cipher()?;
        let key = k.wrapping_key(password)?;
        let enc = xts(c, Mode::Encrypt, &key, dek)?;
        if enc.len() > 64 {
            return Err(crypt_err("the data key is too long"));
        }
        k.dek_enc[..enc.len()].copy_from_slice(&enc);
        k.dek_enc_size = enc.len() as u32;
        Ok(k)
    }
}

fn xts(c: Cipher, mode: Mode, key: &[u8], data: &[u8]) -> Result<Vec<u8>> {
    let iv = [0u8; 16];
    let mut cr = Crypter::new(c, mode, key, Some(&iv)).map_err(|e| crypt_err(e.to_string()))?;
    cr.pad(false);
    let mut out = vec![0u8; data.len() + c.block_size()];
    let mut n = cr.update(data, &mut out).map_err(|e| crypt_err(e.to_string()))?;
    n += cr.finalize(&mut out[n..]).map_err(|e| crypt_err(e.to_string()))?;
    out.truncate(n);
    Ok(out)
}

fn random<const N: usize>() -> [u8; N] {
    let mut b = [0u8; N];
    openssl::rand::rand_bytes(&mut b).expect("the system random generator works");
    b
}

/// Data key size for a cipher name.
pub fn key_size(cipher: &str) -> Result<usize> {
    Ok(match cipher {
        "AES-GCM128" | "AES-CTR128" => 16,
        "AES-GCM256" | "AES-CTR256" | "AES-XTS128-PLAIN64" => 32,
        "AES-XTS256-PLAIN64" => 64,
        c => return Err(crypt_err(format!("unknown cipher '{c}'"))),
    })
}

/// The cipher a key store names.
pub fn cipher_of_key_store(enc: &str) -> Result<String> {
    Ok(KeyStore::decode(enc)?.cipher)
}

/// Data key and cipher of a key store opened by `password`.
pub fn unlock_key_store(enc: &str, password: &str) -> Result<(Vec<u8>, String)> {
    let k = KeyStore::decode(enc)?;
    Ok((k.unlock(password)?, k.cipher))
}

/// A new key store with a fresh data key for `cipher`.
pub fn new_key_store(cipher: &str, password: &str) -> Result<String> {
    let mut dek = vec![0u8; key_size(cipher)?];
    openssl::rand::rand_bytes(&mut dek).map_err(|e| crypt_err(e.to_string()))?;
    Ok(KeyStore::create(password, &dek, cipher)?.encode())
}

/// The same data key under a new password.
pub fn rekey_key_store(enc: &str, old: &str, new: &str) -> Result<String> {
    let k = KeyStore::decode(enc)?;
    let dek = k.unlock(old)?;
    Ok(KeyStore::create(new, &dek, &k.cipher)?.encode())
}

/// User cipher names (`AES-128`, `AES-256`) to the disk and NVRAM cipher.
pub fn disk_cipher(user: &str) -> Result<&'static str> {
    match user.to_ascii_uppercase().as_str() {
        "AES-128" | "AES-XTS128-PLAIN64" => Ok("AES-XTS128-PLAIN64"),
        "AES-256" | "AES-XTS256-PLAIN64" | "" => Ok("AES-XTS256-PLAIN64"),
        c => Err(crypt_err(format!("Unsupported cipher: {c}"))),
    }
}

fn gcm(cipher: &str) -> Result<Cipher> {
    match cipher {
        "AES-GCM128" => Ok(Cipher::aes_128_gcm()),
        "AES-GCM256" => Ok(Cipher::aes_256_gcm()),
        c => Err(crypt_err(format!("settings sealed with '{c}' are not supported"))),
    }
}

/// The machine UUID as VirtualBox hands it to the cipher: its in-memory layout.
pub fn uuid_aad(u: &vbox_model::Uuid) -> [u8; 16] {
    u.to_bytes_le()
}

/// Seals settings text: base64 of IV, tag, ciphertext.
pub fn seal(dek: &[u8], cipher: &str, uuid: &vbox_model::Uuid, plain: &[u8]) -> Result<String> {
    let c = gcm(cipher)?;
    let iv: [u8; 12] = random();
    let mut tag = [0u8; 16];
    let ct = encrypt_aead(c, dek, Some(&iv), &uuid_aad(uuid), plain, &mut tag).map_err(|e| crypt_err(e.to_string()))?;
    let mut out = Vec::with_capacity(28 + ct.len());
    out.extend_from_slice(&iv);
    out.extend_from_slice(&tag);
    out.extend_from_slice(&ct);
    Ok(base64_encode(&out))
}

/// Opens a sealed block; a wrong key or damaged data fails the tag check.
pub fn unseal(dek: &[u8], cipher: &str, uuid: &vbox_model::Uuid, data: &str) -> Result<Vec<u8>> {
    let c = gcm(cipher)?;
    let b = base64_decode(data)?;
    if b.len() < 28 {
        return Err(crypt_err("the sealed settings are too short"));
    }
    decrypt_aead(c, dek, Some(&b[..12]), &uuid_aad(uuid), &b[28..], &b[12..28])
        .map_err(|_| Error::PasswordIncorrect { uuid: format!("{{{uuid}}}") })
}

/// Encryption settings of a newly encrypted machine: the settings key store
/// (AES-GCM256, as VirtualBox seals settings), and an NVRAM key store for
/// the disk cipher, both opened by `password`.
pub fn new_vm_key_stores(cipher: &str, password: &str, password_id: &str) -> Result<(vbox_model::MachineEncryption, String)> {
    let disk = disk_cipher(cipher)?;
    let settings = new_key_store(SETTINGS_CIPHER, password)?;
    let nvram = new_key_store(disk, password)?;
    Ok((vbox_model::MachineEncryption { key_id: password_id.to_string(), key_store: settings, ..Default::default() }, nvram))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_key_store_opens_with_its_password_only() {
        let ks = new_key_store("AES-XTS256-PLAIN64", "secret").unwrap();
        assert_eq!(base64_decode(&ks).unwrap().len(), SIZE);
        let (dek, c) = unlock_key_store(&ks, "secret").unwrap();
        assert_eq!((dek.len(), c.as_str()), (64, "AES-XTS256-PLAIN64"));
        assert!(matches!(unlock_key_store(&ks, "nope"), Err(Error::PasswordIncorrect { .. })));
        let again = rekey_key_store(&ks, "secret", "other").unwrap();
        assert_eq!(unlock_key_store(&again, "other").unwrap().0, dek);
    }

    #[test]
    fn sealed_settings_round_trip_and_bind_the_uuid() {
        let ks = new_key_store(SETTINGS_CIPHER, "pw").unwrap();
        let (dek, c) = unlock_key_store(&ks, "pw").unwrap();
        let u = vbox_model::Uuid::new_v4();
        let s = seal(&dek, &c, &u, b"<Machine/>").unwrap();
        assert_eq!(unseal(&dek, &c, &u, &s).unwrap(), b"<Machine/>");
        assert!(unseal(&dek, &c, &vbox_model::Uuid::new_v4(), &s).is_err());
    }
}

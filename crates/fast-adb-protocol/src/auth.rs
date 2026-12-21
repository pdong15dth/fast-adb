/**
 * [INPUT]: depends on rsa, sha1, pkcs8, rand, base64, rcgen, rustls_pki_types, crate::error::ProtocolError
 * [OUTPUT]: provides AdbKeyPair (load_default, from_pem, generate, save_to_files, sign_token, android_public_key_bytes, self_signed_tls_identity)
 * [POS]: RSA-2048 identity, prehashed SHA-1 signer, and self-signed TLS 1.3 cert generator within fast-adb-protocol
 * [PROTOCOL]: Update this header on change, then check GEMINI.md
 */
use std::path::{Path, PathBuf};

use base64::Engine;
use pkcs8::{DecodePrivateKey, EncodePrivateKey, LineEnding};
use rand::rngs::OsRng;
use rcgen::{CertificateParams, DistinguishedName, KeyPair as RcgenKeyPair};
use rsa::pkcs1::DecodeRsaPrivateKey;
use rsa::pkcs1v15::{Signature, SigningKey, VerifyingKey};
use rsa::signature::hazmat::{PrehashSigner, PrehashVerifier};
use rsa::signature::SignatureEncoding;
use rsa::traits::PublicKeyParts;
use rsa::{BigUint, RsaPrivateKey, RsaPublicKey};
use rustls_pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};
use sha1::Sha1;

use crate::error::{ProtocolError, Result};

const ANDROID_PUBKEY_MODULUS_WORDS: usize = 64; // 2048 bit = 64 * u32

#[derive(Clone)]
pub struct AdbKeyPair {
    private_key: RsaPrivateKey,
    public_key: RsaPublicKey,
    raw_pub_line: Option<String>,
}

impl AdbKeyPair {
    pub fn default_adb_key_paths() -> Option<(PathBuf, PathBuf)> {
        let home = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME"))?;
        let dir = PathBuf::from(home).join(".android");
        Some((dir.join("adbkey"), dir.join("adbkey.pub")))
    }

    pub fn load_default_or_generate() -> Result<Self> {
        if let Some((priv_path, pub_path)) = Self::default_adb_key_paths()
            && priv_path.exists()
        {
            let pub_opt = if pub_path.exists() {
                Some(pub_path.as_path())
            } else {
                None
            };
            if let Ok(kp) = Self::load_from_files(&priv_path, pub_opt) {
                return Ok(kp);
            }
        }
        if let Ok(keys) = std::env::var("ADB_VENDOR_KEYS") {
            for path in std::env::split_paths(&keys) {
                if path.is_file() {
                    let pub_path = PathBuf::from(format!("{}.pub", path.display()));
                    let pub_opt = pub_path.exists().then_some(pub_path);
                    if let Ok(kp) = Self::load_from_files(&path, pub_opt.as_deref()) {
                        return Ok(kp);
                    }
                } else if path.is_dir()
                    && let Ok(entries) = std::fs::read_dir(&path)
                {
                    for entry in entries.flatten() {
                        let candidate = entry.path();
                        if !candidate.is_file()
                            || candidate.extension().and_then(|e| e.to_str()) == Some("pub")
                        {
                            continue;
                        }
                        if let Ok(kp) = Self::load_from_files(&candidate, None) {
                            return Ok(kp);
                        }
                    }
                }
            }
        }
        Self::generate()
    }

    pub fn load_from_files(priv_path: &Path, pub_path: Option<&Path>) -> Result<Self> {
        let pem = std::fs::read_to_string(priv_path)
            .map_err(|e| ProtocolError::Auth(format!("Cannot read {}: {e}", priv_path.display())))?;
        let raw_pub = pub_path
            .and_then(|p| std::fs::read_to_string(p).ok())
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        Self::from_pem(&pem, raw_pub)
    }

    pub fn from_pem(pem: &str, raw_pub_line: Option<String>) -> Result<Self> {
        let private_key = RsaPrivateKey::from_pkcs8_pem(pem)
            .or_else(|_| RsaPrivateKey::from_pkcs1_pem(pem))
            .map_err(|e| ProtocolError::Auth(format!("Invalid RSA private key PEM: {e}")))?;
        let public_key = RsaPublicKey::from(&private_key);
        Ok(Self {
            private_key,
            public_key,
            raw_pub_line,
        })
    }

    pub fn generate() -> Result<Self> {
        let mut rng = OsRng;
        let private_key = RsaPrivateKey::new(&mut rng, 2048)
            .map_err(|e| ProtocolError::Auth(format!("RSA keygen failed: {e}")))?;
        let public_key = RsaPublicKey::from(&private_key);
        Ok(Self {
            private_key,
            public_key,
            raw_pub_line: None,
        })
    }

    pub fn to_pkcs8_pem(&self) -> Result<String> {
        self.private_key
            .to_pkcs8_pem(LineEnding::LF)
            .map(|z| z.to_string())
            .map_err(|e| ProtocolError::Auth(format!("Failed to encode PKCS#8 PEM: {e}")))
    }

    pub fn save_to_files(&self, priv_path: &Path, pub_path: &Path) -> Result<()> {
        if let Some(parent) = priv_path.parent()
            && !parent.as_os_str().is_empty()
        {
            std::fs::create_dir_all(parent)?;
        }
        if let Some(parent) = pub_path.parent()
            && !parent.as_os_str().is_empty()
        {
            std::fs::create_dir_all(parent)?;
        }
        let pem = self.to_pkcs8_pem()?;
        std::fs::write(priv_path, pem)?;
        let pub_bytes = self.android_public_key_bytes();
        let pub_str = String::from_utf8_lossy(pub_bytes.strip_suffix(b"\0").unwrap_or(&pub_bytes));
        std::fs::write(pub_path, format!("{pub_str}\n"))?;
        Ok(())
    }

    // Tao chung chi X.509 self-signed cho TLS 1.3 (A_STLS va wireless pairing)
    pub fn self_signed_tls_identity(
        &self,
    ) -> Result<(CertificateDer<'static>, PrivateKeyDer<'static>)> {
        let rcgen_key = RcgenKeyPair::generate_for(&rcgen::PKCS_ECDSA_P256_SHA256)
            .map_err(|e| ProtocolError::Auth(format!("TLS keygen failed: {e}")))?;
        let mut params = CertificateParams::new(vec!["fast-adb.local".to_string()])
            .map_err(|e| ProtocolError::Auth(format!("Cert params failed: {e}")))?;
        let mut dn = DistinguishedName::new();
        dn.push(rcgen::DnType::CommonName, "fast-adb");
        params.distinguished_name = dn;
        let cert = params
            .self_signed(&rcgen_key)
            .map_err(|e| ProtocolError::Auth(format!("Cert sign failed: {e}")))?;
        let cert_der = cert.der().clone();
        let key_der = PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(rcgen_key.serialize_der()));
        Ok((cert_der, key_der))
    }

    // Ky token 20-byte cua adbd duoi dang digest SHA-1 da tinh san (KHONG hash lai)
    pub fn sign_token(&self, token: &[u8]) -> Result<Vec<u8>> {
        let signing_key = SigningKey::<Sha1>::new(self.private_key.clone());
        let sig: Signature = signing_key
            .sign_prehash(token)
            .map_err(|e| ProtocolError::Auth(format!("RSA prehash sign failed: {e}")))?;
        Ok(sig.to_bytes().to_vec())
    }

    pub fn verify_token_signature(&self, token: &[u8], signature: &[u8]) -> bool {
        let Ok(sig) = Signature::try_from(signature) else {
            return false;
        };
        let verifying_key = VerifyingKey::<Sha1>::new(self.public_key.clone());
        verifying_key.verify_prehash(token, &sig).is_ok()
    }

    // Tra ve chuoi RSAPublicKey base64 + nhan + null terminator theo chuan adbd
    pub fn android_public_key_bytes(&self) -> Vec<u8> {
        if let Some(ref line) = self.raw_pub_line {
            let mut out = line.as_bytes().to_vec();
            out.push(0);
            return out;
        }
        let encoded = encode_android_rsa_pubkey(&self.public_key);
        let mut out = format!("{encoded} fast-adb@host").into_bytes();
        out.push(0);
        out
    }
}

// Chuyen RsaPublicKey thanh struct RSAPublicKey 524-byte (Montgomery) cua Android adbd
fn encode_android_rsa_pubkey(pubkey: &RsaPublicKey) -> String {
    let n = pubkey.n();
    let e = pubkey.e();
    let r32 = BigUint::from(1u64 << 32);
    let n0_inv = r32.clone() - mod_inverse(&(n % &r32), &r32);
    let r = BigUint::from(1u8) << 2048;
    let rr = (&r * &r) % n;

    let mut raw = Vec::with_capacity(524);
    raw.extend_from_slice(&(ANDROID_PUBKEY_MODULUS_WORDS as u32).to_le_bytes());
    raw.extend_from_slice(&biguint_to_le_u32(&n0_inv).to_le_bytes());
    raw.extend_from_slice(&biguint_to_fixed_le_bytes(n, ANDROID_PUBKEY_MODULUS_WORDS * 4));
    raw.extend_from_slice(&biguint_to_fixed_le_bytes(&rr, ANDROID_PUBKEY_MODULUS_WORDS * 4));
    let exp = biguint_to_le_u32(e);
    raw.extend_from_slice(&exp.to_le_bytes());

    base64::engine::general_purpose::STANDARD.encode(raw)
}

fn biguint_to_le_u32(val: &BigUint) -> u32 {
    let bytes = val.to_bytes_le();
    let mut arr = [0u8; 4];
    let n = bytes.len().min(4);
    arr[..n].copy_from_slice(&bytes[..n]);
    u32::from_le_bytes(arr)
}

fn biguint_to_fixed_le_bytes(val: &BigUint, len: usize) -> Vec<u8> {
    let mut bytes = val.to_bytes_le();
    bytes.resize(len, 0);
    bytes
}

// Nghich dao modular modulo 2^32 bang thuat toan Newton-Raphson
fn mod_inverse(a: &BigUint, _modulus: &BigUint) -> BigUint {
    let a_val = biguint_to_le_u32(a);
    let mut inv: u32 = 1;
    for _ in 0..5 {
        inv = inv.wrapping_mul(2u32.wrapping_sub(a_val.wrapping_mul(inv)));
    }
    BigUint::from(inv)
}

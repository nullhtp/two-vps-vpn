use anyhow::{anyhow, Result};
use base64::{
    engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD},
    Engine,
};
use serde::{Deserialize, Serialize};
use x25519_dalek::{x25519, X25519_BASEPOINT_BYTES};

pub fn random<const N: usize>() -> Result<[u8; N]> {
    let mut v = [0; N];
    getrandom::getrandom(&mut v).map_err(|e| anyhow!("OS random generator: {e}"))?;
    Ok(v)
}
pub fn psk() -> Result<String> {
    Ok(STANDARD.encode(random::<32>()?))
}
pub fn valid_key(s: &str) -> bool {
    STANDARD.decode(s).is_ok_and(|v| v.len() == 32)
}
#[derive(Clone, Serialize, Deserialize)]
pub struct KeyPair {
    pub private: String,
    pub public: String,
}
impl KeyPair {
    pub fn generate() -> Result<Self> {
        let mut bytes = random::<32>()?;
        bytes[0] &= 248;
        bytes[31] &= 127;
        bytes[31] |= 64;
        Ok(Self {
            private: STANDARD.encode(bytes),
            public: STANDARD.encode(x25519(bytes, X25519_BASEPOINT_BYTES)),
        })
    }
    pub fn reality() -> Result<Self> {
        let key = Self::generate()?;
        Ok(Self {
            private: URL_SAFE_NO_PAD.encode(STANDARD.decode(key.private)?),
            public: URL_SAFE_NO_PAD.encode(STANDARD.decode(key.public)?),
        })
    }
}
pub fn uuid() -> Result<String> {
    let mut bytes = random::<16>()?;
    bytes[6] = (bytes[6] & 15) | 64;
    bytes[8] = (bytes[8] & 63) | 128;
    let h = hex::encode(bytes);
    Ok(format!(
        "{}-{}-{}-{}-{}",
        &h[..8],
        &h[8..12],
        &h[12..16],
        &h[16..20],
        &h[20..]
    ))
}

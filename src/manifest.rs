use std::collections::HashMap;
use std::io::Read as _;

use base64::Engine as _;

pub const APP_VERSION: &str = match option_env!("BOP_APP_VERSION") {
    Some(v) => v,
    None => "dev",
};

/// The newest song-data format this build can read; see `data_format.txt`.
pub const SUPPORTED_DATA_FORMAT: u32 = 1;

const PUBLIC_KEY_B64: &str = match option_env!("BOP_UPDATE_PUBLIC_KEY") {
    Some(k) => k,
    None => include_str!("../assets/update_public_key.txt"),
};

const RELEASES_URL: &str = "https://github.com/WHCanRC-Media/BookofPraise/releases";

#[derive(Debug, Clone, serde::Deserialize)]
pub struct Asset {
    pub sha256: String,
    pub size: u64,
}

#[derive(Debug, Clone, serde::Deserialize)]
pub struct Manifest {
    pub tag: String,
    pub app_version: String,
    pub data_version: String,
    pub data_format: u32,
    pub assets: HashMap<String, Asset>,
    #[serde(default)]
    pub notes: String,
}

impl Manifest {
    pub fn asset_url(&self, name: &str) -> String {
        format!("{}/download/{}/{name}", releases_url(), self.tag)
    }

    pub fn songs_compatible(&self) -> bool {
        self.data_format <= SUPPORTED_DATA_FORMAT
    }

    pub fn app_is_newer(&self) -> bool {
        is_newer_app_version(&self.app_version, APP_VERSION)
    }
}

fn releases_url() -> String {
    std::env::var("BOP_RELEASE_URL").unwrap_or_else(|_| RELEASES_URL.to_string())
}

/// App versions look like `20261209.224801-c270da7`; the timestamp orders them.
/// Development builds (`dev`) are never offered updates.
pub fn is_newer_app_version(candidate: &str, current: &str) -> bool {
    let stamp = |v: &str| v.split('-').next().unwrap_or("").to_string();
    current != "dev" && stamp(candidate) > stamp(current)
}

fn get_bytes(url: &str) -> Result<Vec<u8>, String> {
    let resp = ureq::get(url)
        .set("User-Agent", "bop-rustapp")
        .call()
        .map_err(|e| format!("Download of {url} failed: {e}"))?;
    let mut bytes = Vec::new();
    resp.into_reader()
        .read_to_end(&mut bytes)
        .map_err(|e| format!("Read of {url} failed: {e}"))?;
    Ok(bytes)
}

fn public_key() -> Result<Vec<u8>, String> {
    base64::engine::general_purpose::STANDARD
        .decode(PUBLIC_KEY_B64.trim())
        .map_err(|e| format!("Invalid update public key: {e}"))
}

pub fn parse_verified(manifest: &[u8], signature: &[u8], public_key: &[u8]) -> Result<Manifest, String> {
    ring::signature::UnparsedPublicKey::new(&ring::signature::ED25519, public_key)
        .verify(manifest, signature)
        .map_err(|_| "Update manifest signature is not valid".to_string())?;
    serde_json::from_slice(manifest).map_err(|e| format!("Invalid update manifest: {e}"))
}

/// Download the latest release's manifest and accept it only if it carries a
/// valid signature from the release key.
pub fn fetch_latest() -> Result<Manifest, String> {
    let base = releases_url();
    let manifest = get_bytes(&format!("{base}/latest/download/manifest.json"))?;
    let signature = get_bytes(&format!("{base}/latest/download/manifest.json.sig"))?;
    parse_verified(&manifest, &signature, &public_key()?)
}

/// Download one of the manifest's assets and check it against the signed size and hash.
pub fn download_asset(manifest: &Manifest, name: &str) -> Result<Vec<u8>, String> {
    let expected = manifest
        .assets
        .get(name)
        .ok_or_else(|| format!("Release {} has no {name}", manifest.tag))?;
    let bytes = get_bytes(&manifest.asset_url(name))?;
    if bytes.len() as u64 != expected.size || sha256_hex(&bytes) != expected.sha256.to_lowercase() {
        return Err(format!("{name} does not match the signed release manifest"));
    }
    Ok(bytes)
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    ring::digest::digest(&ring::digest::SHA256, bytes)
        .as_ref()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use ring::signature::KeyPair as _;

    fn test_key() -> ring::signature::Ed25519KeyPair {
        let rng = ring::rand::SystemRandom::new();
        let pkcs8 = ring::signature::Ed25519KeyPair::generate_pkcs8(&rng).unwrap();
        ring::signature::Ed25519KeyPair::from_pkcs8(pkcs8.as_ref()).unwrap()
    }

    const MANIFEST: &str = r#"{"tag":"20261210","app_version":"20261210.010203-abc1234",
        "data_version":"20261210-abc1234","data_format":1,
        "assets":{"songs.zip":{"sha256":"00","size":1}}}"#;

    #[test]
    fn accepts_correctly_signed_manifest() {
        let key = test_key();
        let sig = key.sign(MANIFEST.as_bytes());
        let m = parse_verified(MANIFEST.as_bytes(), sig.as_ref(), key.public_key().as_ref()).unwrap();
        assert_eq!(m.data_version, "20261210-abc1234");
        assert!(m.songs_compatible());
    }

    #[test]
    fn rejects_tampered_manifest() {
        let key = test_key();
        let sig = key.sign(MANIFEST.as_bytes());
        let tampered = MANIFEST.replace("abc1234", "evil999");
        assert!(parse_verified(tampered.as_bytes(), sig.as_ref(), key.public_key().as_ref()).is_err());
    }

    #[test]
    fn rejects_signature_from_another_key() {
        let sig = test_key().sign(MANIFEST.as_bytes());
        assert!(parse_verified(MANIFEST.as_bytes(), sig.as_ref(), test_key().public_key().as_ref()).is_err());
    }

    #[test]
    fn bundled_public_key_decodes() {
        assert_eq!(public_key().unwrap().len(), 32);
    }

    #[test]
    fn orders_app_versions_by_timestamp() {
        assert!(is_newer_app_version("20261210.000001-bbb", "20261209.235959-aaa"));
        assert!(!is_newer_app_version("20261209.235959-aaa", "20261209.235959-aaa"));
        assert!(!is_newer_app_version("20261208.000000-ccc", "20261209.000000-aaa"));
        assert!(!is_newer_app_version("20261210.000000-bbb", "dev"));
    }
}

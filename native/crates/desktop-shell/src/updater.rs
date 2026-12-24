//! Updates from the existing feed: `https://desktop-updater.deniai.app/
//! {stable|canary}/latest.json` (deni-ai-desktop-updater), Tauri 2 updater
//! format. Artifacts are signed with minisign; the public key is the one the
//! Tauri app ships (`src-tauri/tauri.conf.json`, `plugins.updater.pubkey`), so
//! the same releases update both apps.
//!
//! Which feed: the canary app follows `/canary`, the stable app `/stable`. They
//! install side by side, so one never updates into the other. The canary feed
//! is also read by Tauri builds and lists stable releases too, so canary
//! artifacts have their own keys (`canary-windows-x86_64`), which nothing else
//! looks up.
//!
//! Flow: [`check`] → [`download_and_verify`] (streams to disk while hashing,
//! deletes the file when the signature does not match) → [`install`] (starts
//! the installer; the app should quit right after).

use std::path::{Path, PathBuf};
use std::process::Command;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use futures_util::StreamExt as _;
use minisign_verify::{PublicKey, Signature};
use semver::Version;
use serde::Deserialize;
use tokio::io::AsyncWriteExt as _;

use crate::Flavor;

/// Base64 of the minisign public key file (key id 5705B27773A1F811).
pub const PUBLIC_KEY: &str = "dW50cnVzdGVkIGNvbW1lbnQ6IG1pbmlzaWduIHB1YmxpYyBrZXk6IDU3MDVCMjc3NzNBMUY4MTEKUldRUitLRnpkN0lGVjZ0VVgzY1c1QVBHS0lkYVdOL01RMnFMYVFBZzdVQXZZL3czdzN2UlhFaVoK";

const FEED_BASE: &str = "https://desktop-updater.deniai.app";
const USER_AGENT: &str = "deni-ai-desktop-updater-client";

#[derive(Debug, thiserror::Error)]
pub enum UpdateError {
    #[error("update check failed: {0}")]
    Network(String),
    #[error("the update feed is malformed: {0}")]
    Feed(String),
    #[error("the update signature does not match")]
    Signature,
    #[error("could not save the update: {0}")]
    Io(#[from] std::io::Error),
    #[error("installing updates is not supported on this platform yet")]
    Unsupported,
}

#[derive(Debug, Deserialize)]
pub struct Manifest {
    pub version: String,
    #[serde(default)]
    pub notes: Option<String>,
    #[serde(default)]
    pub pub_date: Option<String>,
    pub platforms: std::collections::HashMap<String, PlatformUpdate>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct PlatformUpdate {
    /// Base64 of the minisign signature file.
    pub signature: String,
    pub url: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UpdateInfo {
    pub version: Version,
    pub notes: Option<String>,
    pub pub_date: Option<String>,
    /// The feed key the artifact was chosen by, e.g. `windows-x86_64`.
    pub target: String,
    pub url: String,
    pub signature: String,
}

pub fn feed_url(flavor: Flavor) -> String {
    let feed = match flavor {
        Flavor::Stable => "stable",
        Flavor::Canary => "canary",
    };
    format!("{FEED_BASE}/{feed}/latest.json")
}

/// The feed keys this build updates from, the preferred one first. On Windows
/// the native app installs with NSIS for the current user.
fn feed_keys(flavor: Flavor) -> Vec<String> {
    let Some(platform) = platform_key() else {
        return Vec::new();
    };
    match flavor {
        Flavor::Canary => vec![format!("canary-{platform}")],
        Flavor::Stable if cfg!(target_os = "windows") => {
            vec![format!("{platform}-nsis"), platform.to_string()]
        }
        Flavor::Stable => vec![platform.to_string()],
    }
}

/// The feed key for this build: the same targets Tauri uses
/// (`windows-x86_64` is the MSI, `windows-aarch64` the NSIS installer,
/// `darwin-*` the `.app.tar.gz`, `linux-*` the AppImage).
pub fn platform_key() -> Option<&'static str> {
    platform_key_for(std::env::consts::OS, std::env::consts::ARCH)
}

pub fn platform_key_for(os: &str, arch: &str) -> Option<&'static str> {
    Some(match (os, arch) {
        ("windows", "x86_64") => "windows-x86_64",
        ("windows", "aarch64") => "windows-aarch64",
        ("macos", "aarch64") => "darwin-aarch64",
        ("macos", "x86_64") => "darwin-x86_64",
        ("linux", "x86_64") => "linux-x86_64",
        ("linux", "aarch64") => "linux-aarch64",
        _ => return None,
    })
}

/// The update for the first of `targets` the feed has, when its version is newer
/// than `current`.
pub fn select(
    manifest: &Manifest,
    current: &str,
    targets: &[impl AsRef<str>],
) -> Result<Option<UpdateInfo>, UpdateError> {
    let parse = |value: &str| Version::parse(value.trim_start_matches('v'));
    let latest = parse(&manifest.version).map_err(|error| UpdateError::Feed(error.to_string()))?;
    let current = parse(current).map_err(|error| UpdateError::Feed(error.to_string()))?;
    if latest <= current {
        return Ok(None);
    }
    let Some((target, platform)) = targets.iter().find_map(|target| {
        let target = target.as_ref();
        Some((target, manifest.platforms.get(target)?))
    }) else {
        return Ok(None);
    };
    Ok(Some(UpdateInfo {
        version: latest,
        notes: manifest.notes.clone().filter(|notes| !notes.is_empty()),
        pub_date: manifest.pub_date.clone(),
        target: target.to_string(),
        url: platform.url.clone(),
        signature: platform.signature.clone(),
    }))
}

fn client() -> Result<reqwest::Client, UpdateError> {
    crate::install_crypto_provider();
    reqwest::Client::builder()
        .user_agent(USER_AGENT)
        .build()
        .map_err(|error| UpdateError::Network(error.to_string()))
}

/// Asks the feed whether a newer version exists for this platform.
pub async fn check(flavor: Flavor, current: &str) -> Result<Option<UpdateInfo>, UpdateError> {
    let targets = feed_keys(flavor);
    if targets.is_empty() {
        return Ok(None);
    }
    let response = client()?
        .get(feed_url(flavor))
        .send()
        .await
        .map_err(|error| UpdateError::Network(error.to_string()))?;
    // The worker answers 204 when there is no release yet.
    if response.status() == reqwest::StatusCode::NO_CONTENT {
        return Ok(None);
    }
    let response = response
        .error_for_status()
        .map_err(|error| UpdateError::Network(error.to_string()))?;
    let bytes = response
        .bytes()
        .await
        .map_err(|error| UpdateError::Network(error.to_string()))?;
    let manifest: Manifest =
        serde_json::from_slice(&bytes).map_err(|error| UpdateError::Feed(error.to_string()))?;
    select(&manifest, current, &targets)
}

fn decode_public_key(base64_key: &str) -> Result<PublicKey, UpdateError> {
    let text = decode_text(base64_key)?;
    PublicKey::decode(&text).map_err(|_| UpdateError::Feed("invalid public key".into()))
}

fn decode_signature(base64_signature: &str) -> Result<Signature, UpdateError> {
    let text = decode_text(base64_signature)?;
    Signature::decode(&text).map_err(|_| UpdateError::Signature)
}

fn decode_text(base64_text: &str) -> Result<String, UpdateError> {
    let bytes = STANDARD
        .decode(base64_text.trim())
        .map_err(|_| UpdateError::Feed("invalid base64".into()))?;
    String::from_utf8(bytes).map_err(|_| UpdateError::Feed("invalid UTF-8".into()))
}

/// Checks a whole artifact against a feed signature with `public_key`
/// (base64 of the key file, normally [`PUBLIC_KEY`]).
pub fn verify(bytes: &[u8], signature: &str, public_key: &str) -> Result<(), UpdateError> {
    let key = decode_public_key(public_key)?;
    let signature = decode_signature(signature)?;
    key.verify(bytes, &signature, false)
        .map_err(|_| UpdateError::Signature)
}

/// Downloads the artifact into `dest_dir`, verifying the signature while
/// streaming. Returns the path of the verified file, named by its type
/// (`.msi`, `-setup.exe`, `.app.tar.gz`, `.AppImage`).
pub async fn download_and_verify(
    info: &UpdateInfo,
    dest_dir: &Path,
) -> Result<PathBuf, UpdateError> {
    download_and_verify_with_key(info, dest_dir, PUBLIC_KEY).await
}

pub async fn download_and_verify_with_key(
    info: &UpdateInfo,
    dest_dir: &Path,
    public_key: &str,
) -> Result<PathBuf, UpdateError> {
    let key = decode_public_key(public_key)?;
    let signature = decode_signature(&info.signature)?;
    let mut verifier = key
        .verify_stream(&signature)
        .map_err(|_| UpdateError::Signature)?;

    tokio::fs::create_dir_all(dest_dir).await?;
    let partial = dest_dir.join(format!("deni-ai-{}-{}.partial", info.version, info.target));
    let response = client()?
        .get(&info.url)
        // The feed points at GitHub API asset URLs, which return the file
        // (through a redirect) only with this header.
        .header("accept", "application/octet-stream")
        .send()
        .await
        .and_then(reqwest::Response::error_for_status)
        .map_err(|error| UpdateError::Network(error.to_string()))?;

    let mut file = tokio::fs::File::create(&partial).await?;
    let mut head = Vec::with_capacity(8);
    let mut body = response.bytes_stream();
    let result: Result<(), UpdateError> = async {
        while let Some(chunk) = body.next().await {
            let chunk = chunk.map_err(|error| UpdateError::Network(error.to_string()))?;
            if head.len() < 8 {
                head.extend(chunk.iter().take(8 - head.len()));
            }
            verifier.update(&chunk);
            file.write_all(&chunk).await?;
        }
        file.flush().await?;
        Ok(())
    }
    .await;
    drop(file);
    if let Err(error) = result {
        let _ = tokio::fs::remove_file(&partial).await;
        return Err(error);
    }
    if verifier.finalize().is_err() {
        let _ = tokio::fs::remove_file(&partial).await;
        return Err(UpdateError::Signature);
    }

    let final_path = dest_dir.join(format!(
        "deni-ai-{}-{}{}",
        info.version,
        info.target,
        extension(&info.target, &head)
    ));
    tokio::fs::rename(&partial, &final_path).await?;
    Ok(final_path)
}

/// File type from the first bytes (MSI files are OLE compound documents, NSIS
/// installers PE executables), falling back to the target.
fn extension(target: &str, head: &[u8]) -> &'static str {
    if head.starts_with(&[0xD0, 0xCF, 0x11, 0xE0]) {
        ".msi"
    } else if head.starts_with(b"MZ") {
        "-setup.exe"
    } else if head.starts_with(&[0x1F, 0x8B]) {
        ".app.tar.gz"
    } else if target.contains("linux") {
        ".AppImage"
    } else {
        ".bin"
    }
}

/// Starts the installer for a verified artifact. The caller should quit the
/// app right after so the installer can replace it.
pub fn install(path: &Path) -> Result<(), UpdateError> {
    if !cfg!(target_os = "windows") {
        // TODO: macOS (unpack the .app.tar.gz over the bundle) and Linux
        // (replace the AppImage), as Tauri's updater does.
        return Err(UpdateError::Unsupported);
    }
    let name = path.to_string_lossy();
    if name.ends_with(".msi") {
        // `/passive` shows progress without questions, like Tauri's default.
        Command::new("msiexec")
            .arg("/i")
            .arg(path)
            .arg("/passive")
            .spawn()?;
    } else if name.ends_with(".exe") {
        // Shows progress without questions, leaves the shortcuts as they are and
        // starts the app again.
        Command::new(path).args(["/P", "/NS", "/R"]).spawn()?;
    } else {
        return Err(UpdateError::Unsupported);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> Manifest {
        serde_json::from_str(include_str!("../tests/fixtures/latest-stable.json")).unwrap()
    }

    #[test]
    fn parses_the_feed_and_selects_this_platform() {
        let manifest = fixture();
        assert!(manifest.platforms.contains_key("windows-x86_64"));
        let update = select(&manifest, "0.1.0", &["windows-x86_64"])
            .unwrap()
            .unwrap();
        assert_eq!(update.target, "windows-x86_64");
        assert!(update.url.starts_with("https://"));
        assert_eq!(update.notes, None, "empty notes become None");
    }

    #[test]
    fn compares_versions() {
        let manifest = fixture();
        let latest = manifest.version.clone();
        assert_eq!(
            select(&manifest, &latest, &["windows-x86_64"]).unwrap(),
            None
        );
        assert_eq!(
            select(&manifest, "99.0.0", &["windows-x86_64"]).unwrap(),
            None
        );
        assert!(
            select(&manifest, &format!("v{latest}-beta.1"), &["windows-x86_64"])
                .unwrap()
                .is_some(),
            "a pre-release of the same version is older"
        );
        assert_eq!(select(&manifest, "0.1.0", &["plan9-x86_64"]).unwrap(), None);
        assert!(select(&manifest, "not-a-version", &["windows-x86_64"]).is_err());
    }

    #[test]
    fn a_canary_release_reaches_canary_apps_only() {
        let manifest: Manifest = serde_json::from_str(
            r#"{ "version": "1.0.0-canary.2", "platforms": {
                "canary-windows-x86_64": { "signature": "", "url": "https://example.com/a" }
            } }"#,
        )
        .unwrap();
        let canary = ["canary-windows-x86_64"];
        let found = |current, targets: &[&str]| {
            select(&manifest, current, targets)
                .unwrap()
                .map(|update| update.target)
        };
        assert_eq!(found("1.0.0-canary.1", &canary).as_deref(), Some(canary[0]));
        assert_eq!(found("1.0.0-canary.2", &canary), None);
        assert_eq!(
            found("0.4.0", &["windows-x86_64-nsis", "windows-x86_64"]),
            None
        );
        // The stable feed, by contrast, has nothing for a canary app.
        assert_eq!(select(&fixture(), "0.1.0", &canary).unwrap(), None);
    }

    #[test]
    fn platform_keys_match_the_feed() {
        assert_eq!(
            platform_key_for("windows", "x86_64"),
            Some("windows-x86_64")
        );
        assert_eq!(
            platform_key_for("windows", "aarch64"),
            Some("windows-aarch64")
        );
        assert_eq!(platform_key_for("macos", "aarch64"), Some("darwin-aarch64"));
        assert_eq!(platform_key_for("linux", "x86_64"), Some("linux-x86_64"));
        assert_eq!(platform_key_for("freebsd", "x86_64"), None);
        let manifest = fixture();
        for (os, arch) in [
            ("windows", "x86_64"),
            ("windows", "aarch64"),
            ("macos", "aarch64"),
            ("macos", "x86_64"),
            ("linux", "x86_64"),
            ("linux", "aarch64"),
        ] {
            let key = platform_key_for(os, arch).unwrap();
            assert!(manifest.platforms.contains_key(key), "{key} is in the feed");
        }
    }

    #[test]
    fn the_shipped_public_key_decodes() {
        decode_public_key(PUBLIC_KEY).unwrap();
        for platform in fixture().platforms.values() {
            decode_signature(&platform.signature).unwrap();
        }
    }

    /// A minisign key pair and prehashed (`ED`) signatures made in the test,
    /// in the same file formats as the feed.
    mod minisign {
        use base64::Engine as _;
        use base64::engine::general_purpose::STANDARD;
        use blake2::{Blake2b512, Digest};
        use ed25519_dalek::{Signer, SigningKey};

        pub struct TestKey {
            key: SigningKey,
            id: [u8; 8],
        }

        impl TestKey {
            pub fn new(seed: u8) -> Self {
                Self {
                    key: SigningKey::from_bytes(&[seed; 32]),
                    id: [seed, 1, 2, 3, 4, 5, 6, 7],
                }
            }

            /// Base64 of the public key file, like `PUBLIC_KEY`.
            pub fn public_key(&self) -> String {
                let mut bin = b"Ed".to_vec();
                bin.extend_from_slice(&self.id);
                bin.extend_from_slice(self.key.verifying_key().as_bytes());
                let file = format!(
                    "untrusted comment: minisign public key\n{}\n",
                    STANDARD.encode(bin)
                );
                STANDARD.encode(file)
            }

            /// Base64 of the signature file, like the feed's `signature`.
            pub fn sign(&self, data: &[u8]) -> String {
                let digest = Blake2b512::digest(data);
                let signature = self.key.sign(&digest).to_bytes();
                let mut bin = b"ED".to_vec();
                bin.extend_from_slice(&self.id);
                bin.extend_from_slice(&signature);
                let trusted = "timestamp:0\tfile:test.msi";
                let mut global = signature.to_vec();
                global.extend_from_slice(trusted.as_bytes());
                let global = self.key.sign(&global).to_bytes();
                let file = format!(
                    "untrusted comment: signature\n{}\ntrusted comment: {trusted}\n{}\n",
                    STANDARD.encode(bin),
                    STANDARD.encode(global)
                );
                STANDARD.encode(file)
            }
        }
    }

    #[test]
    fn verifies_signatures_and_rejects_tampering() {
        let key = minisign::TestKey::new(7);
        let data = b"\xD0\xCF\x11\xE0 pretend msi".to_vec();
        let signature = key.sign(&data);
        verify(&data, &signature, &key.public_key()).unwrap();

        let mut tampered = data.clone();
        tampered[10] ^= 1;
        assert!(matches!(
            verify(&tampered, &signature, &key.public_key()),
            Err(UpdateError::Signature)
        ));
        let other = minisign::TestKey::new(9);
        assert!(verify(&data, &signature, &other.public_key()).is_err());
        // A test signature is not accepted with the shipped key.
        assert!(verify(&data, &signature, PUBLIC_KEY).is_err());
    }

    #[test]
    fn extensions_follow_the_file_contents() {
        assert_eq!(
            extension("windows-x86_64", &[0xD0, 0xCF, 0x11, 0xE0]),
            ".msi"
        );
        assert_eq!(extension("windows-aarch64", b"MZ\x90\0"), "-setup.exe");
        assert_eq!(
            extension("darwin-aarch64", &[0x1F, 0x8B, 8, 0]),
            ".app.tar.gz"
        );
        assert_eq!(extension("linux-x86_64", b"\x7FELF"), ".AppImage");
    }

    /// Downloads the real Windows x64 artifact (about 5 MB) and checks it
    /// against the real signature and key. Network; run on request:
    /// `cargo test -p desktop-shell -- --ignored real_feed`.
    #[tokio::test]
    #[ignore]
    async fn real_feed_artifact_verifies() {
        let info = check(Flavor::Stable, "0.0.1").await.unwrap().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let path = download_and_verify(&info, dir.path()).await.unwrap();
        println!(
            "verified {} ({} bytes)",
            path.display(),
            std::fs::metadata(&path).unwrap().len()
        );
        assert!(std::fs::metadata(&path).unwrap().len() > 1_000_000);
    }
}

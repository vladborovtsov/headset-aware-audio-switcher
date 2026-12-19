//! Update checking and installation from GitHub Releases.
//!
//! Everything here except the HTTPS transport is plain logic behind the [`Http`] trait, so it
//! is tested without a network. Trust model:
//!
//! * the release metadata and assets are fetched over HTTPS from `github.com` only
//!   (asset URLs must start with [`ASSET_URL_PREFIX`]);
//! * the downloaded archive must match its `.sha256` file **and** carry a valid Ed25519
//!   signature (`.sig`) made with the release key whose public half is [`PUBLIC_KEY_HEX`];
//! * nothing is installed unless both checks pass, and installing is only ever started by the
//!   user (`update` command) — a background check only prints a notice.

use ed25519_dalek::{Signature, VerifyingKey};
use sha2::{Digest, Sha256};
use std::fs;
use std::io::{self, Cursor, Read};
use std::path::{Path, PathBuf};

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
pub const REPO: &str = "vladborovtsov/headset-aware-audio-switcher";
pub const EXE_NAME: &str = "headset-aware-audio-switcher.exe";
pub const GUI_EXE_NAME: &str = "headset-aware-audio-switcher-gui.exe";
/// Every program a release archive may contain. The command-line exe is required.
pub const EXE_NAMES: [&str; 2] = [EXE_NAME, GUI_EXE_NAME];
/// Public half of the release signing key (raw Ed25519, hex). Releases are signed in CI with
/// the matching private key, stored as the `UPDATE_SIGNING_KEY` repository secret.
pub const PUBLIC_KEY_HEX: &str = "a3081af04edacabd9484cd99a111688de77fa3323bb804f061d5edc75ca0b850";
pub const ASSET_URL_PREFIX: &str = "https://github.com/vladborovtsov/headset-aware-audio-switcher/releases/download/";

const MAX_API_BYTES: usize = 1 << 20;
const MAX_ZIP_BYTES: usize = 64 << 20;
const MAX_EXE_BYTES: u64 = 64 << 20;
const MAX_SMALL_BYTES: usize = 4096;
/// Seconds between background checks.
pub const CHECK_INTERVAL_SECS: u64 = 24 * 60 * 60;

/// Network access, so the logic can be tested with a fake.
pub trait Http {
    /// GET `url`, failing if the body exceeds `max_bytes`.
    fn get(&self, url: &str, max_bytes: usize) -> Result<Vec<u8>, String>;
}

// ---------------------------------------------------------------------------------------------
// Versions
// ---------------------------------------------------------------------------------------------

/// `major.minor.patch`. Pre-release suffixes are not supported (and are rejected).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Version(pub u64, pub u64, pub u64);

impl Version {
    /// Accepts `1.2.3` and `v1.2.3`.
    pub fn parse(s: &str) -> Option<Self> {
        let s = s.trim().trim_start_matches('v');
        let mut it = s.split('.');
        let v = Version(it.next()?.parse().ok()?, it.next()?.parse().ok()?, it.next()?.parse().ok()?);
        it.next().is_none().then_some(v)
    }

    pub fn current() -> Option<Self> {
        Self::parse(VERSION)
    }
}

impl std::fmt::Display for Version {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}.{}.{}", self.0, self.1, self.2)
    }
}

// ---------------------------------------------------------------------------------------------
// Release metadata
// ---------------------------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Asset {
    pub name: String,
    pub url: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Release {
    pub tag: String,
    pub version: Version,
    pub page_url: String,
    pub zip: Asset,
    pub sha256: Asset,
    pub sig: Asset,
}

pub fn latest_release_url() -> String {
    format!("https://api.github.com/repos/{REPO}/releases/latest")
}

/// Name of the archive CI publishes for `tag`.
pub fn zip_name(tag: &str) -> String {
    format!("headset-aware-audio-switcher-{tag}-windows-x64.zip")
}

/// Parse the body of `GET /repos/{REPO}/releases/latest`.
pub fn parse_latest(json: &[u8]) -> Result<Release, String> {
    let v: serde_json::Value = serde_json::from_slice(json).map_err(|e| format!("unreadable release data: {e}"))?;
    if v["draft"].as_bool() == Some(true) || v["prerelease"].as_bool() == Some(true) {
        return Err("latest release is a draft or pre-release".into());
    }
    let tag = v["tag_name"].as_str().ok_or("release has no tag")?.to_string();
    let version = Version::parse(&tag).ok_or_else(|| format!("unrecognised release tag {tag:?}"))?;
    let page_url = v["html_url"].as_str().unwrap_or_default().to_string();
    let zip_name = zip_name(&tag);
    let find = |name: &str| -> Result<Asset, String> {
        let assets = v["assets"].as_array().ok_or("release has no assets")?;
        let a = assets
            .iter()
            .find(|a| a["name"].as_str() == Some(name))
            .ok_or_else(|| format!("release {tag} has no asset {name}"))?;
        let url = a["browser_download_url"].as_str().ok_or("asset has no download url")?.to_string();
        if !url.starts_with(ASSET_URL_PREFIX) {
            return Err(format!("refusing asset url outside this repository's releases: {url}"));
        }
        Ok(Asset { name: name.to_string(), url })
    };
    Ok(Release {
        zip: find(&zip_name)?,
        sha256: find(&format!("{zip_name}.sha256"))?,
        sig: find(&format!("{zip_name}.sig"))?,
        tag,
        version,
        page_url,
    })
}

/// Ask GitHub for the latest release.
pub fn latest(http: &dyn Http) -> Result<Release, String> {
    parse_latest(&http.get(&latest_release_url(), MAX_API_BYTES)?)
}

// ---------------------------------------------------------------------------------------------
// Verification and extraction
// ---------------------------------------------------------------------------------------------

fn to_hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn from_hex<const N: usize>(s: &str) -> Result<[u8; N], String> {
    let s = s.trim();
    if s.len() != N * 2 || !s.is_ascii() {
        return Err(format!("expected {} hex characters, got {}", N * 2, s.len()));
    }
    let mut out = [0u8; N];
    for (i, byte) in out.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&s[i * 2..i * 2 + 2], 16).map_err(|_| "not valid hex".to_string())?;
    }
    Ok(out)
}

/// Check `zip` against its checksum file (`<sha256>  <name>`) and its hex Ed25519 signature.
pub fn verify(zip: &[u8], sha256_file: &str, sig_hex: &str, public_key_hex: &str) -> Result<(), String> {
    let expected = sha256_file.split_whitespace().next().ok_or("empty checksum file")?.to_ascii_lowercase();
    if expected != to_hex(&Sha256::digest(zip)) {
        return Err("checksum mismatch".into());
    }
    let key = VerifyingKey::from_bytes(&from_hex::<32>(public_key_hex).map_err(|e| format!("bad public key: {e}"))?)
        .map_err(|e| format!("bad public key: {e}"))?;
    let sig = Signature::from_bytes(&from_hex::<64>(sig_hex).map_err(|e| format!("bad signature file: {e}"))?);
    key.verify_strict(zip, &sig).map_err(|_| "signature does not match the release key".to_string())
}

/// Pull the programs out of the release archive: `(canonical file name, bytes)` for every entry
/// named in [`EXE_NAMES`]. The command-line exe must be there; the GUI exe is optional so that
/// older archives still work.
pub fn extract_exes(zip_bytes: &[u8]) -> Result<Vec<(String, Vec<u8>)>, String> {
    let mut archive = zip::ZipArchive::new(Cursor::new(zip_bytes)).map_err(|e| format!("bad archive: {e}"))?;
    let mut found: Vec<(String, Vec<u8>)> = Vec::new();
    for i in 0..archive.len() {
        let file = archive.by_index(i).map_err(|e| format!("bad archive entry: {e}"))?;
        let base = file.name().rsplit(['/', '\\']).next().unwrap_or("").to_string();
        let Some(name) = EXE_NAMES.iter().find(|n| base.eq_ignore_ascii_case(n)) else { continue };
        if !file.is_file() || found.iter().any(|(n, _)| n == name) {
            continue;
        }
        let mut exe = Vec::new();
        file.take(MAX_EXE_BYTES + 1).read_to_end(&mut exe).map_err(|e| format!("cannot read {name}: {e}"))?;
        if exe.len() as u64 > MAX_EXE_BYTES {
            return Err(format!("{name} in archive is implausibly large"));
        }
        if !exe.starts_with(b"MZ") {
            return Err(format!("{name} in archive is not a Windows executable"));
        }
        found.push((name.to_string(), exe));
    }
    if !found.iter().any(|(n, _)| n == EXE_NAME) {
        return Err(format!("{EXE_NAME} not found in the archive"));
    }
    Ok(found)
}

/// Download `release`, verify it against `public_key_hex`, and return the programs in it.
pub fn download_verified(http: &dyn Http, release: &Release, public_key_hex: &str) -> Result<Vec<(String, Vec<u8>)>, String> {
    let zip = http.get(&release.zip.url, MAX_ZIP_BYTES)?;
    let sha = String::from_utf8(http.get(&release.sha256.url, MAX_SMALL_BYTES)?).map_err(|_| "checksum file is not text")?;
    let sig = String::from_utf8(http.get(&release.sig.url, MAX_SMALL_BYTES)?).map_err(|_| "signature file is not text")?;
    verify(&zip, &sha, &sig, public_key_hex)?;
    extract_exes(&zip)
}

// ---------------------------------------------------------------------------------------------
// Replacing the running exe
// ---------------------------------------------------------------------------------------------

/// Which of the two programs is doing the update.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExeKind {
    Cli,
    Gui,
}

impl ExeKind {
    pub fn file_name(self) -> &'static str {
        match self {
            ExeKind::Cli => EXE_NAME,
            ExeKind::Gui => GUI_EXE_NAME,
        }
    }
}

fn sibling(exe: &Path, suffix: &str) -> PathBuf {
    let mut name = exe.file_name().map(|n| n.to_os_string()).unwrap_or_default();
    name.push(suffix);
    exe.with_file_name(name)
}

/// Where the previous exe is parked during an update.
pub fn backup_path(exe: &Path) -> PathBuf {
    sibling(exe, ".old")
}

/// Where each downloaded program goes. The running program is replaced where it actually is,
/// even if the user renamed it; the other one goes next to it under its normal name.
pub fn plan_targets(running: &Path, kind: ExeKind, exes: Vec<(String, Vec<u8>)>) -> Vec<(PathBuf, Vec<u8>)> {
    exes.into_iter()
        .map(|(name, bytes)| {
            let target = if name == kind.file_name() { running.to_path_buf() } else { running.with_file_name(&name) };
            (target, bytes)
        })
        .collect()
}

/// Install every `(path, new bytes)` or none of them. A running Windows exe cannot be
/// overwritten but can be renamed, so each old file is renamed aside (`.old`) and the new one
/// moved in; if anything fails, everything already swapped is put back. A target that does not
/// exist yet (the GUI exe on a first update) is simply created.
pub fn install_exes(targets: &[(PathBuf, Vec<u8>)]) -> io::Result<()> {
    // Phase 1: stage every new file, so a full disk or a bad folder fails before anything moves.
    let mut staged: Vec<PathBuf> = Vec::new();
    for (path, bytes) in targets {
        let tmp = sibling(path, ".new");
        if let Err(e) = fs::write(&tmp, bytes) {
            let _ = fs::remove_file(&tmp);
            for s in &staged {
                let _ = fs::remove_file(s);
            }
            return Err(e);
        }
        staged.push(tmp);
    }
    // Phase 2: swap, remembering how to undo.
    let mut done: Vec<(&PathBuf, bool)> = Vec::new(); // (target, had an old file)
    for ((path, _), tmp) in targets.iter().zip(&staged) {
        let had_old = path.exists();
        let backup = backup_path(path);
        let step = (|| -> io::Result<()> {
            if had_old {
                let _ = fs::remove_file(&backup);
                fs::rename(path, &backup)?;
            }
            if let Err(e) = fs::rename(tmp, path) {
                if had_old {
                    let _ = fs::rename(&backup, path);
                }
                return Err(e);
            }
            Ok(())
        })();
        match step {
            Ok(()) => done.push((path, had_old)),
            Err(e) => {
                for (p, had_old) in done.iter().rev() {
                    let _ = fs::remove_file(p);
                    if *had_old {
                        let _ = fs::rename(backup_path(p), p);
                    }
                }
                for s in &staged {
                    let _ = fs::remove_file(s);
                }
                return Err(e);
            }
        }
    }
    Ok(())
}

/// Swap one exe for `new` (see [`install_exes`]).
pub fn replace_exe_at(exe: &Path, new: &[u8]) -> io::Result<()> {
    install_exes(&[(exe.to_path_buf(), new.to_vec())])
}

/// Delete what an earlier update left behind next to `running`: parked old exes and half-staged
/// new ones, for both programs (best effort; an old exe may still be running).
pub fn remove_leftovers(running: &Path) {
    let mut paths = vec![running.to_path_buf()];
    paths.extend(EXE_NAMES.iter().map(|n| running.with_file_name(n)));
    for p in paths {
        let _ = fs::remove_file(backup_path(&p));
        let _ = fs::remove_file(sibling(&p, ".new"));
    }
}

// ---------------------------------------------------------------------------------------------
// Background-check bookkeeping
// ---------------------------------------------------------------------------------------------

/// What the last check found, persisted between runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct CheckState {
    /// Unix seconds of the last successful check (0 = never).
    pub checked_at: u64,
    pub latest: Option<Version>,
}

impl CheckState {
    pub fn parse(text: &str) -> Self {
        let mut s = Self::default();
        for line in text.lines() {
            match line.split_once('=') {
                Some(("checked_at", v)) => s.checked_at = v.trim().parse().unwrap_or(0),
                Some(("latest", v)) => s.latest = Version::parse(v),
                _ => {}
            }
        }
        s
    }

    pub fn serialize(&self) -> String {
        let mut out = format!("checked_at={}\n", self.checked_at);
        if let Some(v) = self.latest {
            out.push_str(&format!("latest={v}\n"));
        }
        out
    }

    pub fn load(path: &Path) -> Self {
        fs::read_to_string(path).map(|t| Self::parse(&t)).unwrap_or_default()
    }

    pub fn save(&self, path: &Path) {
        if let Some(dir) = path.parent() {
            let _ = fs::create_dir_all(dir);
        }
        let _ = fs::write(path, self.serialize());
    }

    pub fn due(&self, now: u64) -> bool {
        now.saturating_sub(self.checked_at) >= CHECK_INTERVAL_SECS
    }

    /// The newer version recorded by an earlier check, if any.
    pub fn newer_than(&self, current: &Version) -> Option<Version> {
        self.latest.filter(|v| v > current)
    }
}

/// Check GitHub, record the outcome in `state_path`, and return the release if it is newer.
pub fn check_and_record(http: &dyn Http, state_path: &Path, current: &Version, now: u64) -> Result<Option<Release>, String> {
    let release = latest(http)?;
    CheckState { checked_at: now, latest: Some(release.version) }.save(state_path);
    Ok((release.version > *current).then_some(release))
}

pub fn now_secs() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

/// Turn an HTTP error status from GitHub into a message a person can act on.
/// `remaining` and `reset_epoch` are the `x-ratelimit-remaining` / `x-ratelimit-reset` headers.
pub fn describe_http_error(status: u16, remaining: Option<&str>, reset_epoch: Option<&str>, now: u64) -> String {
    let rate_limited = status == 429 || (status == 403 && remaining.map(str::trim) == Some("0"));
    if rate_limited {
        let wait = reset_epoch
            .and_then(|r| r.trim().parse::<u64>().ok())
            .map(|reset| format!("about {} minute(s)", (reset.saturating_sub(now) + 59) / 60))
            .unwrap_or_else(|| "a while".to_string());
        return format!(
            "GitHub's request limit is used up (anonymous clients get 60 requests per hour per network address, \
             shared by everything on your network). Try again in {wait}."
        );
    }
    match status {
        404 => "not found on GitHub (no published release yet?)".to_string(),
        401 | 403 => format!("GitHub refused the request (status {status})"),
        500..=599 => format!("GitHub had a problem (status {status}); try again later"),
        _ => format!("GitHub answered with status {status}"),
    }
}

/// One-line notice shown when a newer version exists.
pub fn notice(current: &Version, latest: &Version) -> String {
    format!(
        "update available: {latest} (you have {current}). Run `headset-aware-audio-switcher update` (or use the update button in the GUI) to install it."
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use ed25519_dalek::{Signer, SigningKey};
    use std::cell::RefCell;
    use std::collections::HashMap;
    use std::io::Write;

    // ---- versions -------------------------------------------------------------------------

    #[test]
    fn parses_versions() {
        assert_eq!(Version::parse("1.2.3"), Some(Version(1, 2, 3)));
        assert_eq!(Version::parse("v0.10.0"), Some(Version(0, 10, 0)));
        assert_eq!(Version::parse(" v2.0.1 "), Some(Version(2, 0, 1)));
        for bad in ["", "1", "1.2", "1.2.3.4", "1.2.x", "v1.2.3-rc1", "latest"] {
            assert_eq!(Version::parse(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn compares_numerically() {
        assert!(Version(0, 10, 0) > Version(0, 9, 9));
        assert!(Version(1, 0, 0) > Version(0, 99, 99));
        assert!(Version(0, 1, 1) > Version(0, 1, 0));
        assert_eq!(Version(0, 1, 0), Version::parse("0.1.0").unwrap());
    }

    #[test]
    fn built_in_version_is_valid() {
        assert!(Version::current().is_some());
    }

    // ---- release parsing ------------------------------------------------------------------

    fn release_json(tag: &str, extra: &str) -> String {
        let z = zip_name(tag);
        let base = format!("{ASSET_URL_PREFIX}{tag}");
        format!(
            r#"{{"tag_name":"{tag}","html_url":"https://github.com/{REPO}/releases/tag/{tag}",{extra}
               "assets":[
                 {{"name":"{z}","browser_download_url":"{base}/{z}"}},
                 {{"name":"{z}.sha256","browser_download_url":"{base}/{z}.sha256"}},
                 {{"name":"{z}.sig","browser_download_url":"{base}/{z}.sig"}}]}}"#
        )
    }

    #[test]
    fn parses_a_release() {
        let r = parse_latest(release_json("v0.2.0", "").as_bytes()).unwrap();
        assert_eq!(r.version, Version(0, 2, 0));
        assert_eq!(r.zip.name, "headset-aware-audio-switcher-v0.2.0-windows-x64.zip");
        assert!(r.sig.url.ends_with("-windows-x64.zip.sig"));
    }

    #[test]
    fn rejects_drafts_prereleases_and_bad_tags() {
        assert!(parse_latest(release_json("v0.2.0", r#""prerelease":true,"#).as_bytes()).is_err());
        assert!(parse_latest(release_json("v0.2.0", r#""draft":true,"#).as_bytes()).is_err());
        assert!(parse_latest(release_json("nightly", "").as_bytes()).is_err());
        assert!(parse_latest(b"not json").is_err());
    }

    #[test]
    fn rejects_missing_assets_and_foreign_urls() {
        let no_sig = release_json("v0.2.0", "").replace(".zip.sig", ".zip.other");
        assert!(parse_latest(no_sig.as_bytes()).unwrap_err().contains("no asset"));

        let foreign = release_json("v0.2.0", "").replace("https://github.com/", "https://evil.example/");
        assert!(parse_latest(foreign.as_bytes()).unwrap_err().contains("refusing"));

        let other_repo = release_json("v0.2.0", "").replace("vladborovtsov/headset", "someone/else");
        assert!(parse_latest(other_repo.as_bytes()).is_err());
    }

    // ---- verification ---------------------------------------------------------------------

    #[test]
    fn accepts_a_signature_made_with_the_ci_command() {
        // Produced with: openssl pkeyutl -sign -rawin -inkey key.pem -in msg -out sig
        let msg = b"headset-aware-audio-switcher test vector";
        let pk = "c5a7bd11f1dece9921826ec70e01c6254db96d5b05b40a55316a785b2a44770b";
        let sig = "0341e98aedbf2b68c1bc29a62bfd3c15d8559a336c321a7c9d5c4fd92653a2c59b90e6145221a6f3edee9e217893d3a95989e042e83ac77f18230f4aace55204";
        let sha = format!("{}  x.zip", to_hex(&Sha256::digest(msg)));
        assert_eq!(verify(msg, &sha, sig, pk), Ok(()));
        assert!(verify(b"tampered", &format!("{}  x.zip", to_hex(&Sha256::digest(b"tampered"))), sig, pk).is_err());
    }

    fn key() -> SigningKey {
        SigningKey::from_bytes(&[7u8; 32])
    }
    fn pk_hex() -> String {
        to_hex(key().verifying_key().as_bytes())
    }
    fn sign(data: &[u8]) -> String {
        to_hex(&key().sign(data).to_bytes())
    }
    fn sha_file(data: &[u8]) -> String {
        format!("{}  x.zip\n", to_hex(&Sha256::digest(data)))
    }

    #[test]
    fn verify_rejects_each_kind_of_tampering() {
        let data = b"archive bytes";
        assert_eq!(verify(data, &sha_file(data), &sign(data), &pk_hex()), Ok(()));
        // Content changed after signing.
        assert!(verify(b"archive bytez", &sha_file(b"archive bytez"), &sign(data), &pk_hex()).is_err());
        // Checksum does not match.
        assert_eq!(verify(data, &sha_file(b"other"), &sign(data), &pk_hex()), Err("checksum mismatch".into()));
        // Signed by a different key.
        let other = SigningKey::from_bytes(&[9u8; 32]);
        let forged = to_hex(&other.sign(data).to_bytes());
        assert!(verify(data, &sha_file(data), &forged, &pk_hex()).unwrap_err().contains("signature"));
        // Garbage inputs.
        assert!(verify(data, "", &sign(data), &pk_hex()).is_err());
        assert!(verify(data, &sha_file(data), "zz", &pk_hex()).is_err());
        assert!(verify(data, &sha_file(data), &sign(data), "00").is_err());
    }

    #[test]
    fn release_key_is_well_formed() {
        assert!(VerifyingKey::from_bytes(&from_hex::<32>(PUBLIC_KEY_HEX).unwrap()).is_ok());
    }

    // ---- archive --------------------------------------------------------------------------

    fn make_zip(entries: &[(&str, &[u8])]) -> Vec<u8> {
        let mut w = zip::ZipWriter::new(Cursor::new(Vec::new()));
        let opts = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
        for (name, data) in entries {
            w.start_file(*name, opts).unwrap();
            w.write_all(data).unwrap();
        }
        w.finish().unwrap().into_inner()
    }

    #[test]
    fn extracts_both_programs() {
        let z = make_zip(&[
            ("pkg/README.md", b"hi"),
            ("pkg/headset-aware-audio-switcher.exe", b"MZ\x90\x00cli"),
            ("pkg/Headset-Aware-Audio-Switcher-GUI.exe", b"MZ\x90\x00gui"),
            ("pkg/other.exe", b"MZ"),
        ]);
        let exes = extract_exes(&z).unwrap();
        assert_eq!(exes.len(), 2, "unrelated exes are ignored");
        assert_eq!(exes[0], (EXE_NAME.to_string(), b"MZ\x90\x00cli".to_vec()));
        assert_eq!(exes[1], (GUI_EXE_NAME.to_string(), b"MZ\x90\x00gui".to_vec()), "canonical name, not the archive's case");
    }

    #[test]
    fn an_archive_with_only_the_cli_still_works() {
        let z = make_zip(&[("pkg/headset-aware-audio-switcher.exe", b"MZ\x90\x00payload")]);
        assert_eq!(extract_exes(&z).unwrap(), vec![(EXE_NAME.to_string(), b"MZ\x90\x00payload".to_vec())]);
    }

    #[test]
    fn extract_rejects_bad_archives() {
        assert!(extract_exes(b"not a zip").is_err());
        assert!(extract_exes(&make_zip(&[("README.md", b"hi")])).unwrap_err().contains("not found"));
        // The GUI alone is not a release: the CLI is required.
        assert!(extract_exes(&make_zip(&[(GUI_EXE_NAME, b"MZ")])).unwrap_err().contains("not found"));
        let not_exe = make_zip(&[("headset-aware-audio-switcher.exe", b"#!/bin/sh")]);
        assert!(extract_exes(&not_exe).unwrap_err().contains("not a Windows executable"));
        let bad_gui = make_zip(&[(EXE_NAME, b"MZ"), (GUI_EXE_NAME, b"nope")]);
        assert!(extract_exes(&bad_gui).unwrap_err().contains("not a Windows executable"));
    }

    // ---- full download flow with a fake network -------------------------------------------

    struct Fake {
        files: HashMap<String, Vec<u8>>,
        requested: RefCell<Vec<String>>,
    }
    impl Http for Fake {
        fn get(&self, url: &str, max: usize) -> Result<Vec<u8>, String> {
            self.requested.borrow_mut().push(url.to_string());
            let body = self.files.get(url).ok_or_else(|| format!("404 {url}"))?;
            if body.len() > max {
                return Err("too big".into());
            }
            Ok(body.clone())
        }
    }

    fn fake_release(tag: &str, zip: &[u8], sig: String) -> (Fake, Release) {
        let json = release_json(tag, "");
        let release = parse_latest(json.as_bytes()).unwrap();
        let mut files = HashMap::new();
        files.insert(latest_release_url(), json.into_bytes());
        files.insert(release.zip.url.clone(), zip.to_vec());
        files.insert(release.sha256.url.clone(), sha_file(zip).into_bytes());
        files.insert(release.sig.url.clone(), sig.into_bytes());
        (Fake { files, requested: RefCell::new(vec![]) }, release)
    }

    #[test]
    fn downloads_verifies_and_extracts() {
        let zip = make_zip(&[("headset-aware-audio-switcher.exe", b"MZnew build")]);
        let (net, release) = fake_release("v0.2.0", &zip, sign(&zip));
        assert_eq!(download_verified(&net, &release, &pk_hex()).unwrap(), vec![(EXE_NAME.to_string(), b"MZnew build".to_vec())]);
    }

    #[test]
    fn refuses_to_install_when_signature_is_wrong() {
        let zip = make_zip(&[("headset-aware-audio-switcher.exe", b"MZevil")]);
        let (net, release) = fake_release("v0.2.0", &zip, sign(b"something else"));
        assert!(download_verified(&net, &release, &pk_hex()).is_err());
    }

    // ---- exe replacement ------------------------------------------------------------------

    fn temp_dir(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("hoas-test-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn replaces_the_exe_and_keeps_a_backup() {
        let d = temp_dir("replace");
        let exe = d.join("tool.exe");
        fs::write(&exe, b"old").unwrap();
        replace_exe_at(&exe, b"new").unwrap();
        assert_eq!(fs::read(&exe).unwrap(), b"new");
        assert_eq!(fs::read(backup_path(&exe)).unwrap(), b"old");
        assert!(!sibling(&exe, ".new").exists());
        remove_leftovers(&exe);
        assert!(!backup_path(&exe).exists());
        let _ = fs::remove_dir_all(d);
    }

    #[test]
    fn failed_replace_leaves_the_old_exe_in_place() {
        let d = temp_dir("fail");
        let exe = d.join("no-such-folder").join("tool.exe"); // cannot even stage the new file
        assert!(replace_exe_at(&exe, b"new").is_err());
        assert!(!exe.exists());
        let _ = fs::remove_dir_all(d);
    }

    #[test]
    fn a_missing_program_is_created() {
        let d = temp_dir("create");
        let exe = d.join("gui.exe");
        replace_exe_at(&exe, b"MZnew").unwrap();
        assert_eq!(fs::read(&exe).unwrap(), b"MZnew");
        assert!(!backup_path(&exe).exists(), "nothing to park");
        assert!(!sibling(&exe, ".new").exists());
        let _ = fs::remove_dir_all(d);
    }

    #[test]
    fn two_programs_are_replaced_together() {
        let d = temp_dir("two");
        let (cli, gui) = (d.join(EXE_NAME), d.join(GUI_EXE_NAME));
        fs::write(&cli, b"old cli").unwrap();
        fs::write(&gui, b"old gui").unwrap();
        install_exes(&[(cli.clone(), b"new cli".to_vec()), (gui.clone(), b"new gui".to_vec())]).unwrap();
        assert_eq!(fs::read(&cli).unwrap(), b"new cli");
        assert_eq!(fs::read(&gui).unwrap(), b"new gui");
        assert_eq!(fs::read(backup_path(&gui)).unwrap(), b"old gui");
        remove_leftovers(&cli);
        assert!(!backup_path(&cli).exists() && !backup_path(&gui).exists());
        let _ = fs::remove_dir_all(d);
    }

    #[test]
    fn a_failure_on_the_second_program_rolls_the_first_back() {
        let d = temp_dir("rollback");
        let (cli, gui) = (d.join(EXE_NAME), d.join(GUI_EXE_NAME));
        fs::write(&cli, b"old cli").unwrap();
        fs::write(&gui, b"old gui").unwrap();
        // The GUI's parking place is taken by a non-empty folder, so it cannot be moved aside.
        let parking = backup_path(&gui);
        fs::create_dir(&parking).unwrap();
        fs::write(parking.join("keep"), b"x").unwrap();

        let err = install_exes(&[(cli.clone(), b"new cli".to_vec()), (gui.clone(), b"new gui".to_vec())]);
        assert!(err.is_err());
        assert_eq!(fs::read(&cli).unwrap(), b"old cli", "first program restored");
        assert_eq!(fs::read(&gui).unwrap(), b"old gui", "second program untouched");
        assert!(!backup_path(&cli).exists());
        assert!(!sibling(&cli, ".new").exists() && !sibling(&gui, ".new").exists(), "staging files cleaned up");
        let _ = fs::remove_dir_all(d);
    }

    #[test]
    fn plan_targets_replaces_the_running_program_where_it_is() {
        let exes = vec![(EXE_NAME.to_string(), b"MZc".to_vec()), (GUI_EXE_NAME.to_string(), b"MZg".to_vec())];
        // Running CLI renamed by the user: it is replaced in place, the GUI goes beside it.
        let t = plan_targets(Path::new("C:/tools/psl.exe"), ExeKind::Cli, exes.clone());
        assert_eq!(t[0].0, Path::new("C:/tools/psl.exe"));
        assert_eq!(t[1].0, Path::new("C:/tools").join(GUI_EXE_NAME));
        let t = plan_targets(Path::new("C:/tools").join(GUI_EXE_NAME).as_path(), ExeKind::Gui, exes);
        assert_eq!(t[0].0, Path::new("C:/tools").join(EXE_NAME));
        assert_eq!(t[1].0, Path::new("C:/tools").join(GUI_EXE_NAME));
    }

    #[test]
    fn leftovers_of_both_programs_are_removed() {
        let d = temp_dir("leftovers");
        for n in [EXE_NAME, GUI_EXE_NAME] {
            fs::write(d.join(format!("{n}.old")), b"x").unwrap();
            fs::write(d.join(format!("{n}.new")), b"x").unwrap();
        }
        fs::write(d.join(EXE_NAME), b"keep").unwrap();
        remove_leftovers(&d.join(EXE_NAME));
        assert_eq!(fs::read_dir(&d).unwrap().count(), 1);
        assert!(d.join(EXE_NAME).exists());
        let _ = fs::remove_dir_all(d);
    }

    // ---- HTTP error messages --------------------------------------------------------------

    #[test]
    fn explains_rate_limits() {
        let m = describe_http_error(403, Some("0"), Some("1000600"), 1000000);
        assert!(m.contains("request limit"), "{m}");
        assert!(m.contains("10 minute(s)"), "{m}");
        // Rounds up, never says 0 minutes while still limited.
        assert!(describe_http_error(403, Some("0"), Some("1000001"), 1000000).contains("1 minute(s)"));
        // Reset already in the past, header missing or unreadable.
        assert!(describe_http_error(403, Some("0"), Some("999"), 1000000).contains("0 minute(s)"));
        assert!(describe_http_error(429, None, None, 0).contains("a while"));
        assert!(describe_http_error(403, Some("0"), Some("soon"), 0).contains("a while"));
    }

    #[test]
    fn other_statuses_get_plain_messages() {
        // A 403 that is not a rate limit is a refusal, not "try again later".
        assert!(describe_http_error(403, Some("12"), None, 0).contains("refused"));
        assert!(describe_http_error(403, None, None, 0).contains("refused"));
        assert!(describe_http_error(404, None, None, 0).contains("not found"));
        assert!(describe_http_error(503, None, None, 0).contains("try again later"));
        assert!(describe_http_error(418, None, None, 0).contains("418"));
    }

    // ---- background check bookkeeping -----------------------------------------------------

    #[test]
    fn check_state_round_trips_and_throttles() {
        let s = CheckState { checked_at: 1000, latest: Some(Version(0, 3, 0)) };
        assert_eq!(CheckState::parse(&s.serialize()), s);
        assert_eq!(CheckState::parse("garbage\nlatest=oops"), CheckState::default());
        assert!(!s.due(1000 + CHECK_INTERVAL_SECS - 1));
        assert!(s.due(1000 + CHECK_INTERVAL_SECS));
        assert!(CheckState::default().due(now_secs()));
        assert_eq!(s.newer_than(&Version(0, 2, 9)), Some(Version(0, 3, 0)));
        assert_eq!(s.newer_than(&Version(0, 3, 0)), None);
    }

    #[test]
    fn check_and_record_reports_only_newer_releases() {
        let d = temp_dir("check");
        let state = d.join("update_state.txt");
        let zip = make_zip(&[("headset-aware-audio-switcher.exe", b"MZ")]);
        let (net, _) = fake_release("v0.2.0", &zip, sign(&zip));

        let found = check_and_record(&net, &state, &Version(0, 1, 0), 5000).unwrap();
        assert_eq!(found.unwrap().version, Version(0, 2, 0));
        assert_eq!(CheckState::load(&state), CheckState { checked_at: 5000, latest: Some(Version(0, 2, 0)) });

        assert!(check_and_record(&net, &state, &Version(0, 2, 0), 6000).unwrap().is_none());
        assert!(check_and_record(&net, &state, &Version(0, 3, 0), 6000).unwrap().is_none());

        let offline = Fake { files: HashMap::new(), requested: RefCell::new(vec![]) };
        assert!(check_and_record(&offline, &state, &Version(0, 1, 0), 7000).is_err());
        assert_eq!(CheckState::load(&state).checked_at, 6000, "a failed check is not recorded");
        let _ = fs::remove_dir_all(d);
    }
}

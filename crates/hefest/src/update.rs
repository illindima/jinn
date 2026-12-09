//! New versions from GitHub releases: `hefest update`, and the app's once-a-day check.
//!
//! Downloads go through the system's `curl` and archives through its `tar` (both ship with
//! macOS, Linux distributions and Windows 10+), the same tools `install.sh` uses, so Hefest
//! needs no TLS stack of its own. The archive's SHA-256 is checked before it is unpacked.

use std::path::Path;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use anyhow::{Context as _, bail};
use hefest_sys::process::background_command;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// Where releases are published.
pub const REPO: &str = "illindima/hefest";
/// This program's version.
pub const CURRENT: &str = env!("CARGO_PKG_VERSION");
/// How often the app looks for a new version.
const CHECK_EVERY: Duration = Duration::from_secs(24 * 60 * 60);

/// The release archive for this platform, as `release.yml` names it.
pub fn asset() -> Option<&'static str> {
    Some(match (std::env::consts::OS, std::env::consts::ARCH) {
        ("macos", "aarch64") => "hefest-aarch64-apple-darwin.tar.gz",
        ("macos", "x86_64") => "hefest-x86_64-apple-darwin.tar.gz",
        ("linux", "x86_64") => "hefest-x86_64-unknown-linux-musl.tar.gz",
        ("linux", "aarch64") => "hefest-aarch64-unknown-linux-musl.tar.gz",
        // Windows on Arm runs the x64 build.
        ("windows", _) => "hefest-x86_64-pc-windows-msvc.zip",
        _ => return None,
    })
}

/// The version in a release URL: `…/releases/tag/v0.2.0` → `0.2.0`.
pub fn version_from_url(url: &str) -> Option<String> {
    let tag = url.trim().rsplit_once("/tag/")?.1;
    let v = tag.trim_end_matches('/').trim_start_matches('v');
    (!v.is_empty() && v.split('.').all(|p| p.parse::<u64>().is_ok())).then(|| v.to_string())
}

/// Whether version `a` is newer than `b` (dotted numbers; anything else is not newer).
pub fn is_newer(a: &str, b: &str) -> bool {
    let parse = |v: &str| -> Option<Vec<u64>> { v.split('.').map(|p| p.parse().ok()).collect() };
    match (parse(a), parse(b)) {
        (Some(a), Some(b)) => a > b,
        _ => false,
    }
}

/// Runs curl with `args`; its output, or what went wrong.
fn curl(args: &[&str]) -> anyhow::Result<Vec<u8>> {
    let out = background_command("curl")
        .args(["-fsSL", "--retry", "2", "--connect-timeout", "10"])
        .args(args)
        .output()
        .context("running curl (is it installed?)")?;
    if !out.status.success() {
        bail!(
            "curl failed: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        );
    }
    Ok(out.stdout)
}

/// The newest released version, from where `releases/latest` redirects (no API, so no
/// rate limit).
pub fn latest() -> anyhow::Result<String> {
    let url = format!("https://github.com/{REPO}/releases/latest");
    let out = curl(&["-I", "-w", "\n%{url_effective}", &url])?;
    let text = String::from_utf8_lossy(&out);
    let last = text.lines().last().unwrap_or_default();
    version_from_url(last).with_context(|| format!("no release found at {last}"))
}

/// Checks `archive` against the `sha256sum`-style line in `sums`.
fn verify(archive: &[u8], sums: &str) -> anyhow::Result<()> {
    let expected = sums
        .split_whitespace()
        .next()
        .unwrap_or_default()
        .to_lowercase();
    let actual: String = Sha256::digest(archive)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    if expected != actual {
        bail!("checksum mismatch (expected {expected}, got {actual})");
    }
    Ok(())
}

/// Downloads release `version` and puts its program at `exe`.
pub fn install(version: &str, exe: &Path) -> anyhow::Result<()> {
    let asset = asset().context("no release build for this platform; build from source")?;
    // A private folder with a random name (0700 on Unix): nobody else can plant or swap
    // files between the checksum check and unpacking.
    let tmp = tempfile::Builder::new()
        .prefix("hefest-update-")
        .tempdir()
        .context("creating a private temporary folder")?;
    let base = format!("https://github.com/{REPO}/releases/download/v{version}");
    // Checked in memory, then written once: what is unpacked is what was checked.
    let bytes = curl(&[&format!("{base}/{asset}")])?;
    let sums = curl(&[&format!("{base}/{asset}.sha256")])?;
    verify(&bytes, &String::from_utf8_lossy(&sums))?;
    let archive = tmp.path().join(asset);
    std::io::Write::write_all(
        &mut std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&archive)?,
        &bytes,
    )?;
    let out = background_command("tar")
        .arg("-xf")
        .arg(&archive)
        .arg("-C")
        .arg(tmp.path())
        .output()
        .context("running tar")?;
    if !out.status.success() {
        bail!(
            "unpacking failed: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        );
    }
    let folder = asset.trim_end_matches(".tar.gz").trim_end_matches(".zip");
    let new = tmp
        .path()
        .join(folder)
        .join(format!("hefest{}", std::env::consts::EXE_SUFFIX));
    hefest_sys::process::replace_exe(&new, exe)
        .with_context(|| format!("replacing {}", exe.display()))
}

/// What the app remembers between checks.
#[derive(Debug, Default, Serialize, Deserialize)]
struct Checked {
    /// Seconds since the Unix epoch.
    at: u64,
    latest: String,
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// The newer release, if any: from the last check when it is less than a day old, else
/// asked from GitHub (and remembered in `file`). Blocking: call it off the UI thread.
pub fn newer_release(file: &Path) -> Option<String> {
    let cached: Option<Checked> = std::fs::read(file)
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok());
    let latest = match cached {
        Some(c) if now().saturating_sub(c.at) < CHECK_EVERY.as_secs() => c.latest,
        _ => {
            let latest = latest()
                .map_err(|e| tracing::info!("update check: {e:#}"))
                .ok()?;
            let checked = Checked {
                at: now(),
                latest: latest.clone(),
            };
            if let Some(dir) = file.parent() {
                let _ = std::fs::create_dir_all(dir);
            }
            if let Ok(bytes) = serde_json::to_vec(&checked) {
                let _ = std::fs::write(file, bytes);
            }
            latest
        }
    };
    is_newer(&latest, CURRENT).then_some(latest)
}

/// What a terminal runs to update this program, when releases exist for this platform.
pub fn command() -> Option<String> {
    asset()?;
    let exe = std::env::current_exe().ok()?;
    let exe = exe.to_string_lossy();
    Some(if !exe.contains(char::is_whitespace) {
        format!("{exe} update")
    } else if std::env::consts::OS == "windows" {
        // PowerShell, the usual Windows shell, runs a quoted path with `&`.
        format!("& \"{exe}\" update")
    } else {
        format!("'{}' update", exe.replace('\'', r"'\''"))
    })
}

/// `hefest update`: installs the newest release over this program.
#[allow(clippy::print_stdout)]
pub fn run() -> anyhow::Result<()> {
    let latest = latest().context("finding the newest release")?;
    if !is_newer(&latest, CURRENT) {
        println!("hefest {CURRENT} is the newest version");
        return Ok(());
    }
    println!("hefest {CURRENT} → {latest}: downloading");
    let exe = std::env::current_exe().context("finding this program")?;
    let at = dunce::canonicalize(&exe).unwrap_or(exe);
    install(&latest, &at)?;
    println!("installed hefest {latest} at {}", at.display());
    Ok(())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn versions_from_release_urls_compare_numerically() {
        let url = "https://github.com/illindima/hefest/releases/tag/v0.10.2";
        assert_eq!(version_from_url(url).as_deref(), Some("0.10.2"));
        assert_eq!(version_from_url("https://github.com/x/y/releases"), None);
        assert_eq!(version_from_url("…/tag/vnext"), None);
        assert!(is_newer("0.10.0", "0.9.9"));
        assert!(is_newer("1.0.0", "0.99.0"));
        assert!(!is_newer("0.1.0", "0.1.0"));
        assert!(!is_newer("0.1.0", "0.2.0"));
        assert!(!is_newer("garbage", "0.1.0"));
    }

    #[test]
    fn this_platform_has_a_release_archive() {
        assert!(asset().is_some_and(|a| a.starts_with("hefest-")));
    }

    #[test]
    fn checksums_are_checked() {
        // sha256("abc")
        let sum = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad  a.tar.gz\n";
        verify(b"abc", sum).unwrap();
        assert!(verify(b"abd", sum).is_err());
    }

    /// Downloads the real latest release: `cargo test -p hefest -- --ignored update`.
    #[test]
    #[ignore = "network"]
    fn installs_the_latest_release() {
        let dir = tempfile::tempdir().unwrap();
        let exe = dir
            .path()
            .join(format!("hefest{}", std::env::consts::EXE_SUFFIX));
        std::fs::write(&exe, b"old").unwrap();
        let version = latest().unwrap();
        install(&version, &exe).unwrap();
        let out = std::process::Command::new(&exe)
            .arg("--version")
            .output()
            .unwrap();
        assert_eq!(
            String::from_utf8_lossy(&out.stdout).trim(),
            format!("hefest {version}")
        );
    }

    #[test]
    fn a_recent_check_is_reused() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("update.json");
        let fresh = Checked {
            at: now(),
            latest: "999.0.0".into(),
        };
        std::fs::write(&file, serde_json::to_vec(&fresh).unwrap()).unwrap();
        // No network: the remembered answer is used.
        assert_eq!(newer_release(&file).as_deref(), Some("999.0.0"));
        let same = Checked {
            at: now(),
            latest: CURRENT.into(),
        };
        std::fs::write(&file, serde_json::to_vec(&same).unwrap()).unwrap();
        assert_eq!(newer_release(&file), None);
    }
}

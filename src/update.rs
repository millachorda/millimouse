//! Automatic updates from the GitHub releases of this project.
//!
//! The daemon checks the latest release; if it is newer, it downloads the installer into the
//! program folder (writable only by administrators, so nothing can swap it before it runs),
//! checks the SHA-256 that GitHub publishes for it, and on exit runs it silently. The installer
//! restarts MilliMouse when it finishes.

use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::Command;

const API: &str = "https://api.github.com/repos/millachorda/millimouse/releases/latest";
const NO_WINDOW: u32 = 0x0800_0000;

pub struct Update {
    pub installer: PathBuf,
}

/// "v1.2.3" or "1.2.3" -> (1, 2, 3).
fn parse(v: &str) -> Option<(u32, u32, u32)> {
    let mut it = v.trim().trim_start_matches('v').split('.').map(|p| p.parse::<u32>().ok());
    Some((it.next()??, it.next()??, it.next()??))
}

pub fn is_newer(tag: &str, current: &str) -> bool {
    matches!((parse(tag), parse(current)), (Some(t), Some(c)) if t > c)
}

fn system32(exe: &str) -> PathBuf {
    PathBuf::from(std::env::var_os("WINDIR").unwrap_or_else(|| "C:\\Windows".into())).join("System32").join(exe)
}

fn curl(args: &[&str]) -> Result<Vec<u8>, String> {
    let out = Command::new(system32("curl.exe"))
        .args(["-sSfL", "--proto", "=https", "--max-time", "300", "-H", "User-Agent: MilliMouse"])
        .args(args)
        .creation_flags(NO_WINDOW)
        .output()
        .map_err(|e| e.to_string())?;
    if out.status.success() {
        Ok(out.stdout)
    } else {
        Err(String::from_utf8_lossy(&out.stderr).trim().to_owned())
    }
}

fn sha256(data: &[u8]) -> Option<String> {
    use windows_sys::Win32::Security::Cryptography::{BCryptHash, BCRYPT_SHA256_ALG_HANDLE};
    let mut out = [0u8; 32];
    let st = unsafe { BCryptHash(BCRYPT_SHA256_ALG_HANDLE, std::ptr::null(), 0, data.as_ptr(), data.len() as u32, out.as_mut_ptr(), 32) };
    (st == 0).then(|| out.iter().map(|b| format!("{b:02x}")).collect())
}

/// Look for a newer release and download its installer. None if up to date or on any error
/// (no network, rate limit, missing digest): the next check tries again.
pub fn fetch() -> Option<Update> {
    fetch_newer_than(env!("CARGO_PKG_VERSION"))
}

fn fetch_newer_than(current: &str) -> Option<Update> {
    let json: serde_json::Value = serde_json::from_slice(&curl(&[API]).ok()?).ok()?;
    let tag = json["tag_name"].as_str()?;
    if !is_newer(tag, current) {
        return None;
    }
    let asset = json["assets"].as_array()?.iter().find(|a| {
        a["name"].as_str().is_some_and(|n| n.starts_with("MilliMouse-Setup-") && n.ends_with(".exe"))
    })?;
    let url = asset["browser_download_url"].as_str()?;
    let want = asset["digest"].as_str()?.strip_prefix("sha256:")?.to_ascii_lowercase();
    if !url.starts_with("https://github.com/millachorda/millimouse/releases/download/") {
        return None;
    }
    let dir = std::env::current_exe().ok()?.parent()?.join("update");
    std::fs::create_dir_all(&dir).ok()?;
    let installer = dir.join("MilliMouse-Setup.exe");
    let data = curl(&[url]).ok()?;
    if sha256(&data)? != want {
        return None;
    }
    std::fs::write(&installer, &data).ok()?;
    Some(Update { installer })
}

/// Run the downloaded installer silently. Call after the daemon has exited and released its
/// mutex, so setup does not wait for it.
pub fn install(u: &Update) {
    let _ = Command::new(&u.installer)
        .args(["/VERYSILENT", "/SUPPRESSMSGBOXES", "/NORESTART", "/SP-"])
        .creation_flags(NO_WINDOW)
        .spawn();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions() {
        assert!(is_newer("v0.3.0", "0.2.0"));
        assert!(is_newer("v0.10.0", "0.9.9"));
        assert!(is_newer("1.0.0", "0.99.0"));
        assert!(!is_newer("v0.2.0", "0.2.0"));
        assert!(!is_newer("v0.1.9", "0.2.0"));
        assert!(!is_newer("v0.3.0-beta", "0.2.0")); // unparsable: never update to it
        assert!(!is_newer("garbage", "0.2.0"));
    }

    /// Real download from GitHub, posing as an old version. Run with `cargo test -- --ignored`.
    #[test]
    #[ignore]
    fn downloads_and_verifies_latest() {
        let u = fetch_newer_than("0.0.1").expect("download or digest check failed");
        assert!(std::fs::metadata(&u.installer).unwrap().len() > 1_000_000);
        assert!(fetch_newer_than("999.0.0").is_none());
    }

    #[test]
    fn sha256_known() {
        assert_eq!(sha256(b"abc").unwrap(), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
    }
}

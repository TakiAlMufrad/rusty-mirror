//! Required updates: the app asks GitHub which release is latest and refuses to run an older version.

use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;

pub const CURRENT: &str = env!("CARGO_PKG_VERSION");

fn ver(v: &str) -> Option<(u32, u32, u32)> {
    let v = v.trim().trim_start_matches('v');
    let mut it = v.split('.').map(|p| p.trim().parse::<u32>().ok());
    Some((it.next()??, it.next().flatten().unwrap_or(0), it.next().flatten().unwrap_or(0)))
}

pub fn is_newer(latest: &str, current: &str) -> bool {
    match (ver(latest), ver(current)) {
        (Some(a), Some(b)) => a > b,
        _ => false,
    }
}

fn curl() -> Command {
    let p = if cfg!(windows) {
        PathBuf::from(std::env::var("SystemRoot").unwrap_or_else(|_| "C:\\Windows".into())).join("System32").join("curl.exe")
    } else {
        PathBuf::from("curl")
    };
    let mut c = Command::new(p);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(0x0800_0000);
    }
    c.stdin(Stdio::null());
    c
}

/// The latest release tag (like "v3.1.0"), or None when offline. Uses the web redirect,
/// so there is no API rate limit.
pub fn latest_tag() -> Option<String> {
    let null = if cfg!(windows) { "NUL" } else { "/dev/null" };
    let out = curl()
        .args(["-s", "--max-time", "8", "-o", null, "-w", "%{redirect_url}"])
        .arg(format!("https://github.com/{}/releases/latest", crate::setup::REPO))
        .stderr(Stdio::null())
        .output()
        .ok()?;
    let url = String::from_utf8_lossy(&out.stdout).trim().to_string();
    let tag = url.rsplit_once("/tag/")?.1.to_string();
    if ver(&tag).is_some() { Some(tag) } else { None }
}

pub fn installer_name(tag: &str) -> String {
    format!("Rusty-Mirror-Setup-{}.exe", tag.trim_start_matches('v'))
}

/// Download the new installer to %TEMP%. `progress` gets bytes so far.
pub fn download(tag: &str, progress: Arc<AtomicU64>) -> Result<PathBuf, String> {
    let file = std::env::temp_dir().join(installer_name(tag));
    let _ = std::fs::remove_file(&file);
    let url = format!("https://github.com/{}/releases/download/{tag}/{}", crate::setup::REPO, installer_name(tag));
    let mut child = curl()
        .args(["-L", "--fail", "--silent", "--show-error", "--retry", "3", "-o"])
        .arg(&file)
        .arg(url)
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| e.to_string())?;
    let st = loop {
        if let Ok(m) = std::fs::metadata(&file) {
            progress.store(m.len(), Ordering::Relaxed);
        }
        match child.try_wait() {
            Ok(Some(s)) => break s,
            Ok(None) => std::thread::sleep(Duration::from_millis(150)),
            Err(e) => return Err(e.to_string()),
        }
    };
    if !st.success() {
        let mut e = String::new();
        if let Some(mut p) = child.stderr.take() {
            use std::io::Read;
            let _ = p.read_to_string(&mut e);
        }
        return Err(format!("The download failed. {}", e.trim()));
    }
    Ok(file)
}

/// Start the installer outside our job object (so it survives our exit). It closes this app,
/// installs over it silently and opens the new version.
pub fn run_installer(file: &PathBuf) -> Result<(), String> {
    let mut c = Command::new(file);
    c.args(["/S", "/LAUNCH"]);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(0x0100_0000); // CREATE_BREAKAWAY_FROM_JOB
    }
    c.spawn().map(|_| ()).map_err(|e| format!("Couldn't start the installer: {e}"))
}

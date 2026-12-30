//! First-run components: the app installs small and downloads its engines from the
//! project's GitHub release, checks each file's SHA-256, then unpacks it.
//! Everything goes to %LOCALAPPDATA%\Rusty Mirror\<part>.

use sha2::{Digest, Sha256};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;

pub const REPO: &str = "TakiAlMufrad/rusty-mirror";
pub const COMPONENTS_TAG: &str = "components-1";

#[derive(Clone, Copy, PartialEq)]
pub struct Part {
    pub key: &'static str,
    pub name: &'static str,
    pub file: &'static str,
    pub sha256: &'static str,
    pub size: u64,
}

include!(concat!(env!("CARGO_MANIFEST_DIR"), "/components.rs"));

pub fn app_data() -> PathBuf {
    std::env::var("LOCALAPPDATA").map(PathBuf::from).unwrap_or_else(|_| std::env::temp_dir()).join("Rusty Mirror")
}

fn exe_dir() -> PathBuf {
    std::env::current_exe().ok().and_then(|p| p.parent().map(|p| p.to_path_buf())).unwrap_or_else(|| PathBuf::from("."))
}

/// A folder next to the exe wins (portable copy / development), otherwise the downloaded one.
pub fn part_dir(p: &Part) -> PathBuf {
    let local = exe_dir().join(p.key);
    if local.is_dir() {
        local
    } else {
        app_data().join(p.key)
    }
}

pub fn url(p: &Part) -> String {
    format!("https://github.com/{REPO}/releases/download/{COMPONENTS_TAG}/{}", p.file)
}

fn hidden(cmd: &mut Command) -> &mut Command {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    cmd
}

fn system_tool(name: &str) -> PathBuf {
    if cfg!(windows) {
        let root = std::env::var("SystemRoot").unwrap_or_else(|_| "C:\\Windows".into());
        PathBuf::from(root).join("System32").join(format!("{name}.exe"))
    } else {
        PathBuf::from(name)
    }
}

fn sha256_file(path: &Path) -> std::io::Result<String> {
    let mut f = std::fs::File::open(path)?;
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 1 << 16];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Ok(h.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

/// Download, verify and unpack one part. `progress` receives the bytes downloaded so far.
pub fn install(p: Part, progress: Arc<AtomicU64>) -> Result<(), String> {
    let base = app_data();
    let dl = base.join("download");
    std::fs::create_dir_all(&dl).map_err(|e| format!("Can't create {}: {e}", dl.display()))?;
    let file = dl.join(p.file);
    let _ = std::fs::remove_file(&file);

    // Windows 10 and 11 ship curl.exe and tar.exe, so the app needs no HTTP or zip code of its own.
    let mut cmd = Command::new(system_tool("curl"));
    cmd.args(["-L", "--fail", "--silent", "--show-error", "--retry", "3", "--connect-timeout", "20", "-o"])
        .arg(&file)
        .arg(url(&p))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    hidden(&mut cmd);
    let mut child = cmd.spawn().map_err(|e| format!("Couldn't start the download: {e}"))?;
    let status = loop {
        if let Ok(m) = std::fs::metadata(&file) {
            progress.store(m.len(), Ordering::Relaxed);
        }
        match child.try_wait() {
            Ok(Some(st)) => break st,
            Ok(None) => std::thread::sleep(Duration::from_millis(150)),
            Err(e) => return Err(e.to_string()),
        }
    };
    if !status.success() {
        let mut err = String::new();
        if let Some(mut e) = child.stderr.take() {
            let _ = e.read_to_string(&mut err);
        }
        let _ = std::fs::remove_file(&file);
        let err = err.trim();
        return Err(if err.is_empty() { "The download failed. Check your internet connection and try again.".into() } else { format!("The download failed: {err}") });
    }
    progress.store(p.size, Ordering::Relaxed);

    let got = sha256_file(&file).map_err(|e| e.to_string())?;
    if got != p.sha256 {
        let _ = std::fs::remove_file(&file);
        return Err("The downloaded file didn't match its fingerprint, so it wasn't installed. Try again.".into());
    }

    let target = base.join(p.key);
    let staging = base.join(format!("{}.new", p.key));
    let _ = std::fs::remove_dir_all(&staging);
    std::fs::create_dir_all(&staging).map_err(|e| e.to_string())?;
    let mut cmd = Command::new(system_tool("tar"));
    cmd.arg("-xf").arg(&file).arg("-C").arg(&staging).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::piped());
    hidden(&mut cmd);
    let out = cmd.output().map_err(|e| format!("Couldn't unpack: {e}"))?;
    if !out.status.success() {
        let _ = std::fs::remove_dir_all(&staging);
        return Err(format!("Couldn't unpack: {}", String::from_utf8_lossy(&out.stderr).trim()));
    }
    let _ = std::fs::remove_dir_all(&target);
    std::fs::rename(&staging, &target).map_err(|e| format!("Couldn't finish installing: {e}"))?;
    let _ = std::fs::remove_file(&file);
    Ok(())
}

/// Windows: put this process in a job that kills every child (scrcpy, adb server, AirPlay
/// receiver) the moment the app exits, even if it crashes or is ended from Task Manager.
#[cfg(windows)]
pub fn kill_children_on_exit() {
    use windows_sys::Win32::System::JobObjects::*;
    use windows_sys::Win32::System::Threading::GetCurrentProcess;
    unsafe {
        let job = CreateJobObjectW(std::ptr::null(), std::ptr::null());
        if job.is_null() {
            return;
        }
        let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
        // BREAKAWAY_OK lets the updater's installer outlive the app; nothing else asks to break away
        info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE | JOB_OBJECT_LIMIT_BREAKAWAY_OK;
        SetInformationJobObject(
            job,
            JobObjectExtendedLimitInformation,
            &info as *const _ as *const core::ffi::c_void,
            std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
        );
        AssignProcessToJobObject(job, GetCurrentProcess());
        // the handle is intentionally kept open for the whole life of the process
    }
}
#[cfg(not(windows))]
pub fn kill_children_on_exit() {}

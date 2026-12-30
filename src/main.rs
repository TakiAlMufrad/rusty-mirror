#![cfg_attr(windows, windows_subsystem = "windows")]

//! Rusty Mirror: a small launcher around scrcpy + adb (Android) and UxPlay (iPhone).
//! Everything runs locally. USB and same-network Wi-Fi are both supported.

mod setup;
mod update;
mod wireless;
mod ui_kit;

use eframe::egui::{self, Color32, Vec2};
use egui_phosphor::regular as ic;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::io::{BufRead, BufReader};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use ui_kit::*;

#[cfg(windows)]
use std::os::windows::process::CommandExt;
#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

const VERSION: &str = "3.1.2";

// ---------- settings ----------
#[derive(Serialize, Deserialize, Clone, PartialEq, Default)]
#[serde(default)]
struct Known {
    id: String,        // hardware serial (ro.serialno)
    name: String,      // model
    last_addr: String, // last ip:port used over Wi-Fi ("" if never)
    via_wifi: bool,
    last_seen: u64,
}

#[derive(Serialize, Deserialize, Clone, PartialEq)]
#[serde(default)]
struct Settings {
    max_size: u32,
    bitrate: u32,
    fps: u32,
    audio: bool,
    screen_off: bool,
    stay_awake: bool,
    on_top: bool,
    view_only: bool,
    show_touches: bool,
    fullscreen: bool,
    record: bool,
    lock_on_close: bool,
    auto_reconnect: bool,
    last_ip: String,
    pair_addr: String,
    recent_ips: Vec<String>,
    known: Vec<Known>,
    ios_name: String,
    ios_res: u32,
    ios_fps: u32,
    ios_audio: bool,
    ios_fullscreen: bool,
    ios_pin: bool,
    ios_autostart: bool,
    /// Android playback: 0 auto (USB none, Wi-Fi 50 ms), 1 lowest delay, 2 smooth (80 ms)
    buffer: u32,
    /// iPhone playback: 1 lowest delay (-vsync no), 2 smooth (timestamped)
    ios_smooth: u32,
    /// Android video codec: 0 H.264, 1 H.265
    codec: u32,
    /// settings layout revision, for one-time migrations
    rev: u32,
}
impl Default for Settings {
    fn default() -> Self {
        Settings {
            max_size: 1600,
            bitrate: 12,
            fps: 0,
            audio: true,
            screen_off: false,
            stay_awake: true,
            on_top: false,
            view_only: false,
            show_touches: false,
            fullscreen: false,
            record: false,
            lock_on_close: false,
            auto_reconnect: false,
            last_ip: String::new(),
            pair_addr: String::new(),
            recent_ips: Vec::new(),
            known: Vec::new(),
            ios_name: String::new(),
            ios_res: 1080,
            ios_fps: 60,
            ios_audio: true,
            ios_fullscreen: false,
            ios_pin: false,
            ios_autostart: false,
            buffer: 0,
            ios_smooth: 1,
            codec: 0,
            rev: 2,
        }
    }
}

fn default_ios_name() -> String {
    let host = std::env::var("COMPUTERNAME").unwrap_or_default();
    if host.is_empty() { "Rusty Mirror".into() } else { format!("Rusty Mirror ({host})") }
}
fn iphone_dir() -> PathBuf {
    setup::part_dir(&setup::IPHONE)
}
fn uxplay_path() -> PathBuf {
    iphone_dir().join(if cfg!(windows) { "uxplay.exe" } else { "uxplay" })
}
fn data_dir() -> PathBuf {
    setup::app_data()
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}
fn ago(t: u64) -> String {
    if t == 0 {
        return "never".into();
    }
    let d = now().saturating_sub(t);
    match d {
        0..=89 => "just now".into(),
        90..=3599 => format!("{} min ago", d / 60),
        3600..=86_399 => format!("{} h ago", d / 3600),
        86_400..=172_799 => "yesterday".into(),
        _ => format!("{} days ago", d / 86_400),
    }
}

fn exe_dir() -> PathBuf {
    std::env::current_exe().ok().and_then(|p| p.parent().map(|p| p.to_path_buf())).unwrap_or_else(|| PathBuf::from("."))
}
fn engine_dir() -> PathBuf {
    setup::part_dir(&setup::ENGINE)
}
fn adb_path() -> PathBuf {
    engine_dir().join(if cfg!(windows) { "adb.exe" } else { "adb" })
}
fn scrcpy_path() -> PathBuf {
    engine_dir().join(if cfg!(windows) { "scrcpy.exe" } else { "scrcpy" })
}
fn settings_path() -> PathBuf {
    // a portable copy keeps settings next to the exe; an installed app keeps them in AppData
    let local = exe_dir().join("settings.json");
    if local.exists() || exe_dir().join("engine").is_dir() {
        local
    } else {
        let _ = std::fs::create_dir_all(data_dir());
        data_dir().join("settings.json")
    }
}
fn record_dir() -> PathBuf {
    std::env::var("USERPROFILE").map(PathBuf::from).unwrap_or_else(|_| exe_dir()).join("Videos").join("Rusty Mirror")
}
fn load_settings() -> Settings {
    std::fs::read_to_string(settings_path()).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
}
fn save_settings(s: &Settings) {
    if let Ok(j) = serde_json::to_string_pretty(s) {
        let tmp = settings_path().with_extension("json.tmp");
        if std::fs::write(&tmp, j).is_ok() {
            let _ = std::fs::rename(&tmp, settings_path());
        }
    }
}

fn hidden(cmd: &mut Command) -> &mut Command {
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);
    cmd
}

fn read_all(p: Option<Box<dyn std::io::Read + Send>>) -> thread::JoinHandle<String> {
    thread::spawn(move || {
        let mut s = String::new();
        if let Some(mut o) = p {
            let _ = o.read_to_string(&mut s);
        }
        s
    })
}

/// Runs adb with a timeout. Returns (success, combined output).
fn adb(args: &[&str], timeout: Duration) -> (bool, String) {
    let mut cmd = Command::new(adb_path());
    cmd.args(args).current_dir(engine_dir()).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    hidden(&mut cmd);
    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => return (false, format!("Could not start adb: {e}")),
    };
    let t1 = read_all(child.stdout.take().map(|p| Box::new(p) as Box<dyn std::io::Read + Send>));
    let t2 = read_all(child.stderr.take().map(|p| Box::new(p) as Box<dyn std::io::Read + Send>));
    let start = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(st)) => break Some(st),
            Ok(None) => {
                if start.elapsed() > timeout {
                    let _ = child.kill();
                    let _ = child.wait();
                    break None;
                }
                thread::sleep(Duration::from_millis(40));
            }
            Err(_) => break None,
        }
    };
    let mut text = t1.join().unwrap_or_default();
    let e = t2.join().unwrap_or_default();
    if !e.trim().is_empty() {
        if !text.is_empty() && !text.ends_with('\n') {
            text.push('\n');
        }
        text.push_str(&e);
    }
    match status {
        Some(st) => (st.success(), text.trim().to_string()),
        None => (false, "adb did not answer in time".into()),
    }
}

// ---------- devices ----------
#[derive(Clone, PartialEq)]
struct Device {
    serial: String,
    state: String,
    model: String,
    hw: String,
}
impl Device {
    fn wireless(&self) -> bool {
        self.serial.contains(':') || self.serial.contains("._adb-tls-connect")
    }
    fn ready(&self) -> bool {
        self.state == "device"
    }
    fn name(&self) -> String {
        if self.model.is_empty() { self.serial.clone() } else { self.model.replace('_', " ") }
    }
}

fn parse_devices(out: &str) -> Vec<Device> {
    let mut v = Vec::new();
    for line in out.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with("List of devices") || line.starts_with('*') {
            continue;
        }
        let mut parts = line.split_whitespace();
        let (Some(serial), Some(state)) = (parts.next(), parts.next()) else { continue };
        let mut model = String::new();
        for p in parts {
            if let Some(m) = p.strip_prefix("model:") {
                model = m.to_string();
            }
        }
        v.push(Device { serial: serial.into(), state: state.into(), model, hw: String::new() });
    }
    v
}

fn phone_ip(serial: &str) -> Option<String> {
    let (_, out) = adb(&["-s", serial, "shell", "ip", "-f", "inet", "addr", "show", "wlan0"], Duration::from_secs(6));
    for l in out.lines() {
        if let Some(rest) = l.trim().strip_prefix("inet ") {
            if let Some(ip) = rest.split('/').next() {
                return Some(ip.trim().to_string());
            }
        }
    }
    let (_, out) = adb(&["-s", serial, "shell", "ip", "route"], Duration::from_secs(6));
    for l in out.lines() {
        let w: Vec<&str> = l.split_whitespace().collect();
        if let Some(i) = w.iter().position(|x| *x == "src") {
            if let Some(ip) = w.get(i + 1) {
                if !ip.starts_with("127.") {
                    return Some(ip.to_string());
                }
            }
        }
    }
    None
}

fn with_port(addr: &str) -> String {
    let a = addr.trim();
    if a.contains(':') { a.to_string() } else { format!("{a}:5555") }
}

/// adb connect + make sure the device is really usable afterwards.
fn try_connect(addr: &str) -> Result<(), String> {
    let (_, out) = adb(&["connect", addr], Duration::from_secs(10));
    let lo = out.to_lowercase();
    if !(lo.contains("connected to") && !lo.contains("cannot") && !lo.contains("failed")) {
        return Err(if out.is_empty() { "no answer".into() } else { out });
    }
    for _ in 0..8 {
        thread::sleep(Duration::from_millis(400));
        let (_, st) = adb(&["-s", addr, "get-state"], Duration::from_secs(4));
        if st.trim() == "device" {
            return Ok(());
        }
    }
    let _ = adb(&["disconnect", addr], Duration::from_secs(4));
    Err("the phone didn't answer (is Wi-Fi debugging still on?)".into())
}

fn enable_wifi(serial: &str) -> Result<String, String> {
    let ip = phone_ip(serial).ok_or("couldn't find the phone's Wi-Fi address. Is the phone on Wi-Fi?")?;
    let (ok, out) = adb(&["-s", serial, "tcpip", "5555"], Duration::from_secs(10));
    if !ok {
        return Err(format!("couldn't turn on Wi-Fi debugging: {out}"));
    }
    let addr = format!("{ip}:5555");
    thread::sleep(Duration::from_millis(1500));
    let mut last = String::new();
    for _ in 0..4 {
        match try_connect(&addr) {
            Ok(()) => return Ok(addr),
            Err(e) => last = e,
        }
        thread::sleep(Duration::from_millis(1000));
    }
    Err(format!("Wi-Fi mode is on, but the PC couldn't reach {addr} ({last}). Are both on the same network?"))
}

fn capitalize(s: &str) -> String {
    let mut c = s.chars();
    match c.next() {
        Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
        None => String::new(),
    }
}

// ---------- messages from worker threads ----------
enum Msg {
    Devices(Vec<Device>),
    Log(Level, String),
    Toast(Level, String),
    Connected(String),
    Mirror(String, String),
    AdbReady,
    Installed(&'static str, Result<(), String>),
    Scan(Vec<wireless::Found>),
    QrDone(Result<String, String>),
    Latest(Option<String>),
    UpdateFile(Result<PathBuf, String>),
    Ios(u64, String),
    Done,
}

#[derive(Clone, Copy, PartialEq)]
enum Level {
    Info,
    Ok,
    Warn,
    Err,
}
impl Level {
    fn color(self) -> Color32 {
        match self {
            Level::Info => MUTED,
            Level::Ok => SUCCESS,
            Level::Warn => WARN,
            Level::Err => DANGER,
        }
    }
}

/// "Connect again": tries the last Wi-Fi address, then the address the phone
/// advertises on the network (Android 11+ wireless debugging, the port changes
/// every time), then switching a USB-connected phone to Wi-Fi.
fn reconnect_job(tx: &Sender<Msg>, k: Known, mirror: bool) {
    let _ = tx.send(Msg::Log(Level::Info, format!("Looking for {}...", k.name)));
    let done = |addr: String| {
        let _ = tx.send(Msg::Connected(addr.clone()));
        let _ = tx.send(Msg::Toast(Level::Ok, format!("{} connected.", k.name)));
        if mirror {
            let _ = tx.send(Msg::Mirror(addr, k.name.clone()));
        }
    };
    if !k.last_addr.is_empty() && try_connect(&k.last_addr).is_ok() {
        return done(k.last_addr.clone());
    }
    let (_, out) = adb(&["mdns", "services"], Duration::from_secs(6));
    for l in out.lines() {
        if l.contains("_adb-tls-connect") && !k.id.is_empty() && l.contains(&k.id) {
            if let Some(addr) = l.split_whitespace().last() {
                if addr.contains(':') && try_connect(addr).is_ok() {
                    return done(addr.to_string());
                }
            }
        }
    }
    let (_, list) = adb(&["devices"], Duration::from_secs(6));
    for d in parse_devices(&list).into_iter().filter(|d| d.ready() && !d.wireless()) {
        let (_, hw) = adb(&["-s", &d.serial, "shell", "getprop", "ro.serialno"], Duration::from_secs(5));
        if hw.trim() == k.id {
            match enable_wifi(&d.serial) {
                Ok(addr) => return done(addr),
                Err(_) => {
                    let _ = tx.send(Msg::Toast(Level::Ok, format!("{} is connected by USB.", k.name)));
                    if mirror {
                        let _ = tx.send(Msg::Mirror(d.serial.clone(), k.name.clone()));
                    }
                    return;
                }
            }
        }
    }
    let _ = tx.send(Msg::Toast(
        Level::Err,
        format!(
            "Couldn't reach {}. Check it's on the same Wi-Fi. If the phone restarted, plug it in once or turn Wireless debugging back on.",
            k.name
        ),
    ));
}

#[derive(Clone, Copy, PartialEq)]
enum Page {
    Devices,
    Iphone,
    Wireless,
    Settings,
    Shortcuts,
    Activity,
}

struct Session {
    serial: String,
    child: Child,
}

#[derive(Clone, Copy, PartialEq)]
enum IosStatus {
    Off,
    Starting,
    Waiting,
    Connected,
    Mirroring,
}

struct Ios {
    child: Option<Child>,
    run: u64,
    status: IosStatus,
    pin: String,
    client: String,
    engine_ok: bool,
    started: Instant,
}

struct App {
    s: Settings,
    saved: Settings,
    tx: Sender<Msg>,
    rx: Receiver<Msg>,
    hw_cache: Arc<Mutex<HashMap<String, (String, String)>>>,
    devices: Vec<Device>,
    sessions: Vec<Session>,
    log: Vec<(Level, String)>,
    toast: Option<(Level, String, Instant)>,
    last_poll: Instant,
    poll_inflight: bool,
    busy: u32,
    busy_label: String,
    ip_input: String,
    pair_addr: String,
    pair_code: String,
    engine_ok: bool,
    adb_ready: bool,
    page: Page,
    hero_idx: usize,
    ios: Ios,
    dl: Option<(setup::Part, Arc<std::sync::atomic::AtomicU64>, Option<String>)>,
    logo: egui::TextureHandle,
    scan: Option<Vec<wireless::Found>>,
    scanning: bool,
    qr: Option<wireless::QrPair>,
    update_required: Option<String>,
    update_dl: Option<(Arc<std::sync::atomic::AtomicU64>, Option<String>)>,
    last_update_check: Instant,
}

impl App {
    fn new(cc: &eframe::CreationContext) -> Self {
        install_theme(&cc.egui_ctx);
        let mut s = load_settings();
        s.known.sort_by(|a, b| b.last_seen.cmp(&a.last_seen));
        let (tx, rx) = channel();
        let engine_ok = adb_path().exists() && scrcpy_path().exists();
        let mut app = App {
            ip_input: s.last_ip.clone(),
            pair_addr: s.pair_addr.clone(),
            saved: s.clone(),
            s,
            tx,
            rx,
            hw_cache: Arc::new(Mutex::new(HashMap::new())),
            devices: Vec::new(),
            sessions: Vec::new(),
            log: Vec::new(),
            toast: None,
            last_poll: Instant::now() - Duration::from_secs(10),
            poll_inflight: false,
            busy: 0,
            busy_label: String::new(),
            pair_code: String::new(),
            engine_ok,
            adb_ready: false,
            page: match std::env::var("PM_PAGE").as_deref() {
                Ok("wireless") => Page::Wireless,
                Ok("iphone") => Page::Iphone,
                Ok("settings") => Page::Settings,
                Ok("shortcuts") => Page::Shortcuts,
                Ok("activity") => Page::Activity,
                _ => Page::Devices,
            },
            hero_idx: 0,
            dl: None,
            scan: None,
            scanning: false,
            qr: None,
            update_required: None,
            update_dl: None,
            last_update_check: Instant::now(),
            logo: cc.egui_ctx.load_texture("logo", egui::ColorImage::from_rgba_unmultiplied([96, 96], include_bytes!("../logo96.rgba")), egui::TextureOptions::LINEAR),
            ios: Ios { child: None, run: 0, status: IosStatus::Off, pin: String::new(), client: String::new(), engine_ok: uxplay_path().exists(), started: Instant::now() },
        };
        if app.s.rev < 2 {
            // 3.1: follow the phone's refresh rate instead of a 60 fps cap
            app.s.fps = 0;
            app.s.rev = 2;
        }
        app.check_update(&cc.egui_ctx);
        wireless::start_listening();
        if app.s.ios_name.trim().is_empty() {
            app.s.ios_name = default_ios_name();
        }
        if app.s.ios_autostart && app.ios.engine_ok {
            app.start_ios();
        }
        if engine_ok {
            app.start_engine(&cc.egui_ctx);
        } else {
            app.install_part(&cc.egui_ctx, setup::ENGINE);
        }
        app
    }

    fn start_engine(&mut self, ctx: &egui::Context) {
        self.push(Level::Info, "Starting adb...".into());
        let auto = if self.s.auto_reconnect { self.s.known.first().cloned() } else { None };
        self.job(ctx, "Starting", move |tx| {
            let (ok, out) = adb(&["start-server"], Duration::from_secs(25));
            if ok {
                let _ = tx.send(Msg::AdbReady);
                if let Some(k) = auto {
                    reconnect_job(tx, k, false);
                }
            } else {
                let _ = tx.send(Msg::Toast(Level::Err, format!("adb failed to start: {out}")));
            }
        });
    }

    fn install_part(&mut self, ctx: &egui::Context, p: setup::Part) {
        if matches!(self.dl, Some((_, _, None))) {
            return;
        }
        let prog = Arc::new(std::sync::atomic::AtomicU64::new(0));
        self.dl = Some((p, prog.clone(), None));
        self.push(Level::Info, format!("Downloading the {} from GitHub...", p.name.to_lowercase()));
        let tx = self.tx.clone();
        let ctx = ctx.clone();
        thread::spawn(move || {
            let r = setup::install(p, prog);
            let _ = tx.send(Msg::Installed(p.key, r));
            ctx.request_repaint();
        });
    }

    fn download_card(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, p: setup::Part, title: &str, body: &str) {
        hero(ui, false, |ui| {
            ui.horizontal(|ui| {
                if p.key == "iphone" { iphone_art(ui, false, false) } else { phone_art(ui, false) }
                ui.add_space(24.0);
                ui.vertical(|ui| {
                    ui.add_space(6.0);
                    ui.label(heading(title, 20.0));
                    ui.add_space(4.0);
                    ui.add(egui::Label::new(txt(body, 14.0, MUTED)).wrap());
                    ui.add_space(16.0);
                    let mb = p.size as f32 / 1_048_576.0;
                    match &self.dl {
                        Some((dp, prog, None)) if dp.key == p.key => {
                            let got = prog.load(std::sync::atomic::Ordering::Relaxed) as f32;
                            let f = (got / p.size as f32).clamp(0.0, 1.0);
                            progress_bar(ui, f, 320.0);
                            ui.add_space(6.0);
                            ui.label(mono(&format!("{:.1} of {:.1} MB", got / 1_048_576.0, mb), 12.0, FAINT));
                            ctx.request_repaint_after(Duration::from_millis(100));
                        }
                        Some((dp, _, Some(err))) if dp.key == p.key => {
                            let err = err.clone();
                            ui.add(egui::Label::new(txt(&err, 13.0, DANGER)).wrap());
                            ui.add_space(10.0);
                            if btn_big(ui, Kind::Primary, Some(ic::ARROW_CLOCKWISE), "Try again").clicked() {
                                self.dl = None;
                                self.install_part(ctx, p);
                            }
                        }
                        Some(_) => {
                            ui.label(txt("Waiting for the other download to finish", 13.0, FAINT));
                        }
                        None => {
                            if btn_big(ui, Kind::Primary, Some(ic::DOWNLOAD_SIMPLE), &format!("Download ({mb:.0} MB)")).clicked() {
                                self.install_part(ctx, p);
                            }
                        }
                    }
                });
            });
        });
        ui.add_space(12.0);
        ui.label(txt(&format!("From github.com/{} · checked against a built-in SHA-256 fingerprint", setup::REPO), 12.0, FAINT));
    }

    fn check_update(&mut self, ctx: &egui::Context) {
        self.last_update_check = Instant::now();
        if let Ok(t) = std::env::var("RM_FAKE_LATEST") {
            let _ = self.tx.send(Msg::Latest(Some(t)));
            return;
        }
        let tx = self.tx.clone();
        let ctx = ctx.clone();
        thread::spawn(move || {
            let _ = tx.send(Msg::Latest(update::latest_tag()));
            ctx.request_repaint();
        });
    }

    fn start_update(&mut self, ctx: &egui::Context) {
        let Some(tag) = self.update_required.clone() else { return };
        let prog = Arc::new(std::sync::atomic::AtomicU64::new(0));
        self.update_dl = Some((prog.clone(), None));
        let tx = self.tx.clone();
        let ctx = ctx.clone();
        thread::spawn(move || {
            let _ = tx.send(Msg::UpdateFile(update::download(&tag, prog)));
            ctx.request_repaint();
        });
    }

    fn start_scan(&mut self, ctx: &egui::Context) {
        if self.scanning || !self.adb_ready {
            return;
        }
        self.scanning = true;
        let tx = self.tx.clone();
        let ctx = ctx.clone();
        thread::spawn(move || {
            let _ = tx.send(Msg::Scan(wireless::scan()));
            ctx.request_repaint();
        });
    }

    fn start_qr(&mut self, ctx: &egui::Context) {
        if let Some(q) = self.qr.take() {
            q.stop.store(true, std::sync::atomic::Ordering::Relaxed);
        }
        let q = wireless::QrPair::new();
        let (name, pass, status, stop) = (q.name.clone(), q.pass.clone(), q.status.clone(), q.stop.clone());
        self.qr = Some(q);
        let tx = self.tx.clone();
        let ctx = ctx.clone();
        let ctx2 = ctx.clone();
        thread::spawn(move || {
            let r = wireless::qr_worker(name, pass, status, stop);
            let _ = tx.send(Msg::QrDone(r));
            ctx2.request_repaint();
        });
        ctx.request_repaint();
    }

    fn page_update(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let tag = self.update_required.clone().unwrap_or_default();
        ui.vertical_centered(|ui| {
            ui.add_space((ui.available_height() * 0.22).max(40.0));
            ui.add(egui::Image::new((self.logo.id(), Vec2::splat(72.0))));
            ui.add_space(20.0);
            ui.label(heading("Update required", 28.0));
            ui.add_space(6.0);
            ui.label(txt(&format!("Rusty Mirror {} is out. This version ({}) can't be used anymore", tag.trim_start_matches('v'), update::CURRENT), 14.0, MUTED));
            ui.add_space(24.0);
            match &self.update_dl {
                None => {
                    if btn_big(ui, Kind::Primary, Some(ic::DOWNLOAD_SIMPLE), "Update now").clicked() {
                        self.start_update(ctx);
                    }
                }
                Some((prog, None)) => {
                    let got = prog.load(std::sync::atomic::Ordering::Relaxed) as f32 / 1_048_576.0;
                    ui.add(egui::Spinner::new().size(18.0).color(MUTED));
                    ui.add_space(8.0);
                    ui.label(mono(&format!("Downloading {got:.1} MB"), 12.0, FAINT));
                    ctx.request_repaint_after(Duration::from_millis(100));
                }
                Some((_, Some(err))) => {
                    let err = err.clone();
                    ui.label(txt(&err, 13.0, DANGER));
                    ui.add_space(12.0);
                    if btn_big(ui, Kind::Primary, Some(ic::ARROW_CLOCKWISE), "Try again").clicked() {
                        self.start_update(ctx);
                    }
                }
            }
            ui.add_space(16.0);
            ui.label(txt("Takes a few seconds. The app closes, updates and opens again by itself", 12.0, FAINT));
        });
    }

    fn push(&mut self, l: Level, t: String) {
        self.log.push((l, t));
        if self.log.len() > 400 {
            let n = self.log.len() - 400;
            self.log.drain(0..n);
        }
    }
    fn toast(&mut self, l: Level, t: String) {
        self.push(l, t.clone());
        self.toast = Some((l, t, Instant::now()));
    }

    fn job<F: FnOnce(&Sender<Msg>) + Send + 'static>(&mut self, ctx: &egui::Context, label: &str, f: F) {
        let tx = self.tx.clone();
        let ctx = ctx.clone();
        self.busy += 1;
        self.busy_label = label.to_string();
        thread::spawn(move || {
            f(&tx);
            let _ = tx.send(Msg::Done);
            ctx.request_repaint();
        });
    }

    fn poll_devices(&mut self, ctx: &egui::Context) {
        if self.poll_inflight || !self.engine_ok || !self.adb_ready {
            return;
        }
        self.poll_inflight = true;
        self.last_poll = Instant::now();
        let tx = self.tx.clone();
        let ctx = ctx.clone();
        let cache = self.hw_cache.clone();
        thread::spawn(move || {
            let (ok, out) = adb(&["devices", "-l"], Duration::from_secs(8));
            let mut list = if ok { parse_devices(&out) } else { Vec::new() };
            for d in list.iter_mut().filter(|d| d.ready()) {
                let cached = cache.lock().ok().and_then(|c| c.get(&d.serial).cloned());
                let (hw, model) = match cached {
                    Some(v) => v,
                    None => {
                        let (ok1, hw) = adb(&["-s", &d.serial, "shell", "getprop", "ro.serialno"], Duration::from_secs(5));
                        let (ok2, model) = adb(&["-s", &d.serial, "shell", "getprop", "ro.product.model"], Duration::from_secs(5));
                        let v = (
                            if ok1 { hw.trim().to_string() } else { String::new() },
                            if ok2 { model.trim().to_string() } else { String::new() },
                        );
                        if !v.0.is_empty() {
                            if let Ok(mut c) = cache.lock() {
                                c.insert(d.serial.clone(), v.clone());
                            }
                        }
                        v
                    }
                };
                d.hw = hw;
                if !model.is_empty() {
                    d.model = model; // nicer name, e.g. "SM-A525F" -> keeps dashes, spaces
                }
            }
            let _ = tx.send(Msg::Devices(list));
            ctx.request_repaint();
        });
    }

    fn update_known(&mut self) {
        let t = now();
        for d in self.devices.iter().filter(|d| d.ready() && !d.hw.is_empty()) {
            let addr = if d.serial.contains(':') && !d.serial.contains("._adb") { d.serial.clone() } else { String::new() };
            match self.s.known.iter_mut().find(|k| k.id == d.hw) {
                Some(k) => {
                    if k.name != d.name() {
                        k.name = d.name();
                    }
                    if !addr.is_empty() && k.last_addr != addr {
                        k.last_addr = addr.clone();
                    }
                    if k.via_wifi != d.wireless() {
                        k.via_wifi = d.wireless();
                    }
                    if t.saturating_sub(k.last_seen) > 60 {
                        k.last_seen = t;
                    }
                }
                None => {
                    self.s.known.insert(0, Known { id: d.hw.clone(), name: d.name(), last_addr: addr, via_wifi: d.wireless(), last_seen: t });
                    self.s.known.truncate(8);
                    self.hero_idx = 0;
                }
            }
        }
    }

    fn device_for_known(&self, k: &Known) -> Option<Device> {
        let mut c: Vec<&Device> = self.devices.iter().filter(|d| d.ready() && d.hw == k.id).collect();
        c.sort_by_key(|d| !d.wireless());
        c.first().map(|d| (*d).clone())
    }

    fn reconnect(&mut self, ctx: &egui::Context, k: Known, mirror: bool) {
        if let Some(d) = self.device_for_known(&k) {
            if mirror {
                self.start_mirror(&d.serial, &d.name());
            } else {
                self.toast(Level::Ok, format!("{} is already connected.", k.name));
            }
            return;
        }
        self.job(ctx, "Connecting", move |tx| reconnect_job(tx, k, mirror));
    }

    fn go_wireless(&mut self, ctx: &egui::Context, serial: String) {
        self.push(Level::Info, "Switching to Wi-Fi...".into());
        self.job(ctx, "Going wireless", move |tx| match enable_wifi(&serial) {
            Ok(addr) => {
                let _ = tx.send(Msg::Connected(addr.clone()));
                let _ = tx.send(Msg::Toast(Level::Ok, format!("Connected over Wi-Fi ({addr}). You can unplug the cable.")));
            }
            Err(e) => {
                let _ = tx.send(Msg::Toast(Level::Err, capitalize(&e)));
            }
        });
    }

    fn connect_ip(&mut self, ctx: &egui::Context, raw: String) {
        let addr = with_port(&raw);
        if addr.trim_end_matches(":5555").len() < 3 {
            self.toast(Level::Warn, "Type the phone's IP address first.".into());
            return;
        }
        self.push(Level::Info, format!("Connecting to {addr}..."));
        self.job(ctx, "Connecting", move |tx| match try_connect(&addr) {
            Ok(()) => {
                let _ = tx.send(Msg::Connected(addr.clone()));
                let _ = tx.send(Msg::Toast(Level::Ok, format!("Connected to {addr}.")));
            }
            Err(e) => {
                let _ = tx.send(Msg::Toast(Level::Err, format!("Couldn't connect to {addr}: {e}")));
            }
        });
    }

    fn pair(&mut self, ctx: &egui::Context) {
        let addr = self.pair_addr.trim().to_string();
        let code = self.pair_code.trim().to_string();
        if !addr.contains(':') || code.is_empty() {
            self.toast(Level::Warn, "Enter the pairing IP:port and the 6-digit code from the phone.".into());
            return;
        }
        self.s.pair_addr = addr.clone();
        self.push(Level::Info, format!("Pairing with {addr}..."));
        self.job(ctx, "Pairing", move |tx| {
            let (_, out) = adb(&["pair", &addr, &code], Duration::from_secs(20));
            if out.to_lowercase().contains("successfully paired") {
                let _ = tx.send(Msg::Log(Level::Ok, "Paired. Connecting...".into()));
                let host = addr.rsplit_once(':').map(|(h, _)| h.to_string()).unwrap_or_default();
                match wireless::connect_after_pair(&host, &|_| {}) {
                    Some(a) => {
                        let _ = tx.send(Msg::Connected(a.clone()));
                        let _ = tx.send(Msg::Toast(Level::Ok, format!("Paired and connected ({a}).")));
                    }
                    None => {
                        let _ = tx.send(Msg::Toast(
                            Level::Warn,
                            "Paired, but couldn't connect yet. Type the IP:port from the main Wireless debugging screen under Connect by address.".into(),
                        ));
                    }
                }
            } else {
                let _ = tx.send(Msg::Toast(Level::Err, format!("Pairing failed: {}", out.trim())));
            }
        });
        self.pair_code.clear();
    }

    fn disconnect(&mut self, ctx: &egui::Context, serial: String) {
        self.job(ctx, "Disconnecting", move |tx| {
            let (_, out) = adb(&["disconnect", &serial], Duration::from_secs(8));
            let _ = tx.send(Msg::Log(Level::Info, out));
        });
    }

    fn start_mirror(&mut self, serial: &str, name: &str) {
        if self.mirroring(serial) {
            self.toast(Level::Warn, format!("{name} is already open."));
            return;
        }
        let s = &self.s;
        let mut args: Vec<String> = vec!["-s".into(), serial.to_string(), format!("--window-title={name}")];
        if s.max_size > 0 {
            args.push(format!("--max-size={}", s.max_size));
        }
        args.push(format!("--video-bit-rate={}M", s.bitrate));
        // 0 = no cap: follow the phone's own refresh rate (90/120 Hz phones judder when capped at 60)
        if s.fps > 0 {
            args.push(format!("--max-fps={}", s.fps));
        }
        if s.codec == 1 {
            args.push("--video-codec=h265".into());
        }
        args.push("--hwdec=auto".into());
        // a small playback buffer absorbs Wi-Fi jitter so frames come out evenly spaced
        let wifi = serial.contains(':');
        let buf = match s.buffer {
            1 => 0,
            2 => 80,
            _ => if wifi { 50 } else { 0 },
        };
        if buf > 0 {
            args.push(format!("--video-buffer={buf}"));
        }
        // present frames in step with the monitor (no tearing, even pacing) unless "Lowest delay"
        let vsync = if s.buffer == 1 { "0" } else { "1" };
        if !s.audio {
            args.push("--no-audio".into());
        }
        if s.view_only {
            args.push("--no-control".into());
        } else {
            if s.screen_off {
                args.push("--turn-screen-off".into());
            }
            if s.stay_awake {
                args.push("--stay-awake".into());
            }
            if s.show_touches {
                args.push("--show-touches".into());
            }
            if s.lock_on_close {
                args.push("--power-off-on-close".into());
            }
        }
        if s.on_top {
            args.push("--always-on-top".into());
        }
        if s.fullscreen {
            args.push("--fullscreen".into());
        }
        let mut rec = None;
        if s.record {
            let dir = record_dir();
            let _ = std::fs::create_dir_all(&dir);
            let file = dir.join(format!("phone-{}.mp4", now()));
            args.push(format!("--record={}", file.display()));
            rec = Some(file);
        }
        let mut cmd = Command::new(scrcpy_path());
        cmd.args(&args)
            .current_dir(engine_dir())
            .env("ADB", adb_path())
            .env("SCRCPY_ICON_PATH", engine_dir().join("scrcpy.png"))
            .env("SDL_RENDER_VSYNC", vsync)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        hidden(&mut cmd);
        match cmd.spawn() {
            Ok(mut child) => {
                let pipes: Vec<Box<dyn std::io::Read + Send>> = [
                    child.stdout.take().map(|p| Box::new(p) as Box<dyn std::io::Read + Send>),
                    child.stderr.take().map(|p| Box::new(p) as Box<dyn std::io::Read + Send>),
                ]
                .into_iter()
                .flatten()
                .collect();
                for pipe in pipes {
                    let tx = self.tx.clone();
                    thread::spawn(move || {
                        for line in BufReader::new(pipe).lines().map_while(Result::ok) {
                            let l = line.trim().to_string();
                            if l.is_empty() || l.starts_with("scrcpy ") || l.contains("https://github.com") {
                                continue;
                            }
                            let lv = if l.starts_with("ERROR") {
                                Level::Err
                            } else if l.starts_with("WARN") {
                                Level::Warn
                            } else {
                                Level::Info
                            };
                            let _ = tx.send(Msg::Log(lv, l));
                        }
                    });
                }
                if let Some(f) = rec {
                    self.push(Level::Info, format!("Recording to {}", f.display()));
                }
                self.toast(Level::Ok, format!("Opening {name}"));
                self.sessions.push(Session { serial: serial.to_string(), child });
            }
            Err(e) => self.toast(Level::Err, format!("Couldn't start the mirror: {e}")),
        }
    }

    fn stop_mirror(&mut self, serial: &str) {
        if let Some(i) = self.sessions.iter().position(|s| s.serial == serial) {
            let mut s = self.sessions.remove(i);
            let _ = s.child.kill();
            let _ = s.child.wait();
            self.push(Level::Info, "Mirror closed.".into());
        }
    }

    fn remember_ip(&mut self, addr: &str) {
        if !addr.contains(':') {
            return;
        }
        self.s.last_ip = addr.to_string();
        self.ip_input = addr.to_string();
        self.s.recent_ips.retain(|x| x != addr);
        self.s.recent_ips.insert(0, addr.to_string());
        self.s.recent_ips.truncate(6);
    }

    fn mirroring(&self, serial: &str) -> bool {
        self.sessions.iter().any(|s| s.serial == serial)
    }

    // ----- iPhone (AirPlay receiver, view only) -----
    fn start_ios(&mut self) {
        if self.ios.child.is_some() {
            return;
        }
        let s = &self.s;
        let name = if s.ios_name.trim().is_empty() { default_ios_name() } else { s.ios_name.trim().to_string() };
        let (w, h) = if s.ios_res == 720 { (1280, 720) } else { (1920, 1080) };
        let mut args: Vec<String> = vec![
            "-n".into(),
            name.clone(),
            "-nh".into(),
            "-s".into(),
            format!("{w}x{h}@{}", s.ios_fps),
            "-fps".into(),
            s.ios_fps.to_string(),
            // decode, convert and present on the GPU: frames never leave video memory
            "-vd".into(),
            "d3d11h264dec".into(),
            "-vc".into(),
            "d3d11convert".into(),
            "-vs".into(),
            "d3d11videosink".into(),
            "-nohold".into(),
        ];
        if s.ios_smooth != 2 {
            // show each frame the moment it is decoded instead of on the iPhone's timestamp schedule
            args.push("-vsync".into());
            args.push("no".into());
        }
        if s.ios_audio {
            args.push("-as".into());
            args.push("wasapisink".into());
        } else {
            args.push("-a".into());
        }
        if s.ios_fullscreen {
            args.push("-fs".into());
        }
        self.ios.pin.clear();
        if s.ios_pin {
            let n = (now() as u32).wrapping_mul(2654435761) % 9000 + 1000;
            self.ios.pin = n.to_string();
            args.push(format!("-pin{}", self.ios.pin));
        }
        let dir = iphone_dir();
        let data = data_dir();
        let _ = std::fs::create_dir_all(&data);
        let path = format!("{};{}", dir.display(), std::env::var("PATH").unwrap_or_default());
        let mut cmd = Command::new(uxplay_path());
        cmd.args(&args)
            .current_dir(&dir)
            .env("PATH", path)
            .env("GST_PLUGIN_SYSTEM_PATH", dir.join("plugins"))
            .env("GST_PLUGIN_PATH", "")
            .env("GST_REGISTRY", data.join("gst-registry.bin"))
            .env("HOME", &data)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        hidden(&mut cmd);
        match cmd.spawn() {
            Ok(mut child) => {
                self.ios.run += 1;
                let run = self.ios.run;
                let pipes: Vec<Box<dyn std::io::Read + Send>> = [
                    child.stdout.take().map(|p| Box::new(p) as Box<dyn std::io::Read + Send>),
                    child.stderr.take().map(|p| Box::new(p) as Box<dyn std::io::Read + Send>),
                ]
                .into_iter()
                .flatten()
                .collect();
                for pipe in pipes {
                    let tx = self.tx.clone();
                    thread::spawn(move || {
                        for line in BufReader::new(pipe).lines().map_while(Result::ok) {
                            let l = line.trim().to_string();
                            const NOISE: [&str; 9] = ["libav", "FFmpeg", "distributions", "in such cases", "plugin feature is installed",
                                "to rebuild it", "rm -rf", "corrupted", "Required gstreamer"];
                            if !l.is_empty() && !NOISE.iter().any(|n| l.contains(n)) {
                                let _ = tx.send(Msg::Ios(run, l));
                            }
                        }
                    });
                }
                self.ios.child = Some(child);
                self.ios.status = IosStatus::Starting;
                self.ios.started = Instant::now();
                self.ios.client.clear();
                self.push(Level::Info, format!("Starting the iPhone receiver as \"{name}\"..."));
            }
            Err(e) => self.toast(Level::Err, format!("Couldn't start the iPhone receiver: {e}")),
        }
    }

    fn stop_ios(&mut self) {
        if let Some(mut c) = self.ios.child.take() {
            let _ = c.kill();
            let _ = c.wait();
            self.push(Level::Info, "iPhone receiver stopped.".into());
        }
        self.ios.status = IosStatus::Off;
        self.ios.client.clear();
    }

    fn ios_line(&mut self, l: String) {
        let lo = l.to_lowercase();
        if self.ios.status == IosStatus::Starting && lo.contains("initialized server socket") {
            self.ios.status = IosStatus::Waiting;
        }
        if let Some(i) = lo.find("connection request from ") {
            // "connection request from NAME (MODEL) with deviceID = ..."
            let rest = &l[i + "connection request from ".len()..];
            self.ios.client = rest.split(" (").next().unwrap_or("").trim().to_string();
            if self.ios.status != IosStatus::Mirroring {
                self.ios.status = IosStatus::Connected;
            }
        }
        if lo.contains("must now enter pin") {
            self.toast(Level::Info, format!("Type {} on your iPhone.", self.ios.pin));
        }
        if lo.contains("begin streaming to gstreamer video") && self.ios.status != IosStatus::Mirroring {
            self.ios.status = IosStatus::Mirroring;
            let who = if self.ios.client.is_empty() { "iPhone".to_string() } else { self.ios.client.clone() };
            self.toast(Level::Ok, format!("{who} is mirroring."));
        }
        if lo.contains("mirror->running is no longer true") || lo.contains("lost connection with client") || lo.contains("disconnecting on software request") {
            if matches!(self.ios.status, IosStatus::Connected | IosStatus::Mirroring) {
                self.ios.status = IosStatus::Waiting;
                self.push(Level::Info, "iPhone stopped mirroring.".into());
            }
        }
        let lv = if lo.contains("error") || lo.contains("failed") { Level::Warn } else { Level::Info };
        self.push(lv, format!("iPhone: {l}"));
    }
}

// ---------- UI ----------
impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        while let Ok(m) = self.rx.try_recv() {
            match m {
                Msg::Devices(d) => {
                    self.poll_inflight = false;
                    self.devices = d;
                    self.update_known();
                }
                Msg::Log(l, t) => {
                    if !t.is_empty() {
                        self.push(l, t)
                    }
                }
                Msg::Toast(l, t) => self.toast(l, t),
                Msg::Connected(a) => {
                    self.remember_ip(&a);
                    self.last_poll = Instant::now() - Duration::from_secs(10);
                }
                Msg::Mirror(serial, name) => self.start_mirror(&serial, &name),
                Msg::Installed(key, r) => match r {
                    Ok(()) => {
                        self.dl = None;
                        if key == "engine" {
                            self.engine_ok = adb_path().exists() && scrcpy_path().exists();
                            self.toast(Level::Ok, "All set. Plug in your phone.".into());
                            if self.engine_ok {
                                self.start_engine(ctx);
                            }
                        } else {
                            self.ios.engine_ok = uxplay_path().exists();
                            self.toast(Level::Ok, "iPhone support installed.".into());
                        }
                    }
                    Err(e) => {
                        self.push(Level::Err, e.clone());
                        if let Some(d) = self.dl.as_mut() {
                            d.2 = Some(e);
                        }
                    }
                },
                Msg::Scan(found) => {
                    self.scanning = false;
                    self.scan = Some(found);
                }
                Msg::QrDone(r) => {
                    let keep = matches!(&r, Err(e) if e.is_empty());
                    match r {
                        Ok(addr) => {
                            self.qr = None;
                            if !addr.is_empty() {
                                self.remember_ip(&addr);
                            }
                            self.toast(Level::Ok, "Paired and connected. Press Mirror on the Android page.".into());
                            self.last_poll = Instant::now() - Duration::from_secs(10);
                        }
                        Err(e) if !keep => {
                            if let Some(q) = &self.qr {
                                *q.status.lock().unwrap() = e.clone();
                                q.done.store(true, std::sync::atomic::Ordering::Relaxed);
                            }
                            self.push(Level::Err, e);
                        }
                        Err(_) => {}
                    }
                }
                Msg::Latest(tag) => {
                    if let Some(t) = tag {
                        if update::is_newer(&t, update::CURRENT) {
                            self.push(Level::Warn, format!("Update required: {t}"));
                            self.update_required = Some(t);
                        }
                    }
                }
                Msg::UpdateFile(r) => match r {
                    Ok(file) => match update::run_installer(&file) {
                        Ok(()) => {
                            self.stop_ios();
                            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                        }
                        Err(e) => self.update_dl = Some((Arc::new(Default::default()), Some(e))),
                    },
                    Err(e) => self.update_dl = Some((Arc::new(Default::default()), Some(e))),
                },
                Msg::AdbReady => {
                    self.adb_ready = true;
                    self.push(Level::Ok, "Engine ready.".into());
                }
                Msg::Ios(run, l) => {
                    if run == self.ios.run && self.ios.child.is_some() {
                        self.ios_line(l);
                    }
                }
                Msg::Done => self.busy = self.busy.saturating_sub(1),
            }
        }
        if let Some(c) = self.ios.child.as_mut() {
            if let Ok(Some(st)) = c.try_wait() {
                self.ios.child = None;
                if self.ios.status != IosStatus::Off {
                    self.toast(Level::Err, format!("The iPhone receiver stopped ({st}). See Activity for details."));
                }
                self.ios.status = IosStatus::Off;
            }
        }
        if self.ios.status == IosStatus::Starting && self.ios.child.is_some() && self.ios.started.elapsed() > Duration::from_secs(3) {
            // uxplay prints little when idle; if it is still alive after a moment, it is listening
            self.ios.status = IosStatus::Waiting;
        }
        let mut closed = 0;
        self.sessions.retain_mut(|s| match s.child.try_wait() {
            Ok(None) => true,
            _ => {
                closed += 1;
                false
            }
        });
        if closed > 0 {
            self.push(Level::Info, "Mirror window closed.".into());
        }
        if self.last_poll.elapsed() > Duration::from_secs(2) {
            self.poll_devices(ctx);
        }
        if self.s != self.saved {
            save_settings(&self.s);
            self.saved = self.s.clone();
        }
        if let Some((_, _, t)) = &self.toast {
            if t.elapsed() > Duration::from_secs(6) {
                self.toast = None;
            }
        }
        ctx.request_repaint_after(Duration::from_millis(if self.busy > 0 || self.toast.is_some() { 33 } else { 500 }));

        if self.last_update_check.elapsed() > Duration::from_secs(1800) {
            self.check_update(ctx);
        }
        if self.update_required.is_some() {
            egui::CentralPanel::default().frame(egui::Frame::none().fill(BG)).show(ctx, |ui| self.page_update(ui, ctx));
            return;
        }
        self.sidebar(ctx);
        egui::CentralPanel::default()
            .frame(egui::Frame::none().fill(BG).inner_margin(egui::Margin { left: 36.0, right: 36.0, top: 30.0, bottom: 0.0 }))
            .show(ctx, |ui| {
                if !self.engine_ok {
                    ui.set_max_width((ui.available_width() - 14.0).min(820.0));
                    page_header(ui, "Welcome to Rusty Mirror", "One last step before your first mirror");
                    ui.add_space(24.0);
                    self.download_card(
                        ui,
                        ctx,
                        setup::ENGINE,
                        "Getting the Android engine",
                        "Rusty Mirror downloads scrcpy and adb once. After that it works offline.",
                    );
                    return;
                }
                egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                    ui.set_max_width((ui.available_width() - 14.0).min(820.0));
                    match self.page {
                        Page::Devices => self.page_devices(ui, ctx),
                        Page::Wireless => self.page_wireless(ui, ctx),
                        Page::Iphone => self.page_iphone(ui, ctx),
                        Page::Settings => self.page_settings(ui),
                        Page::Shortcuts => self.page_shortcuts(ui),
                        Page::Activity => self.page_activity(ui),
                    }
                    ui.add_space(80.0);
                });
            });
        self.toast_overlay(ctx);
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        save_settings(&self.s);
        self.stop_ios(); // the receiver has no window of its own when idle, so never leave it behind
        for sess in self.sessions.iter_mut() {
            let _ = sess.child.kill();
        }
        if self.engine_ok {
            // stop the adb server politely; the job object kills anything that is left
            let _ = adb(&["kill-server"], Duration::from_secs(3));
        }
    }
}

impl App {
    fn sidebar(&mut self, ctx: &egui::Context) {
        egui::SidePanel::left("side")
            .exact_width(240.0)
            .resizable(false)
            .show_separator_line(false)
            .frame(egui::Frame::none().fill(SIDEBAR).inner_margin(egui::Margin { left: 14.0, right: 14.0, top: 22.0, bottom: 18.0 }))
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.add_space(4.0);
                    ui.add(egui::Image::new((self.logo.id(), Vec2::splat(34.0))));
                    ui.add_space(6.0);
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 1.0;
                        ui.label(semi("Rusty Mirror", 15.0, TEXT));
                        ui.label(txt(&format!("Version {VERSION}"), 11.5, FAINT));
                    });
                });
                ui.add_space(26.0);
                let n_ready = self.devices.iter().filter(|d| d.ready()).count();
                let ios_badge = match self.ios.status {
                    IosStatus::Off => None,
                    IosStatus::Mirroring => Some("Live".to_string()),
                    _ => Some("On".to_string()),
                };
                let items: [(Page, &str, &str, Option<String>); 6] = [
                    (Page::Devices, ic::DEVICE_MOBILE, "Android", if n_ready > 0 { Some(n_ready.to_string()) } else { None }),
                    (Page::Iphone, ic::APPLE_LOGO, "iPhone", ios_badge),
                    (Page::Wireless, ic::WIFI_HIGH, "Wireless", None),
                    (Page::Settings, ic::SLIDERS_HORIZONTAL, "Mirror settings", None),
                    (Page::Shortcuts, ic::KEYBOARD, "Shortcuts", None),
                    (Page::Activity, ic::PULSE, "Activity", None),
                ];
                for (p, icon, label, badge) in items {
                    if nav_item(ui, icon, label, self.page == p, badge.as_deref()).clicked() {
                        self.page = p;
                    }
                    ui.add_space(2.0);
                }
                ui.with_layout(egui::Layout::bottom_up(egui::Align::Min), |ui| {
                    let (c, t) = if !self.engine_ok {
                        (WARN, "Setting up".to_string())
                    } else if self.busy > 0 {
                        (INFO, format!("{}...", self.busy_label))
                    } else if self.adb_ready {
                        (SUCCESS, "Ready".to_string())
                    } else {
                        (WARN, "Starting...".to_string())
                    };
                    status_box(ui, c, &t, self.busy > 0);
                });
            });
    }

    fn toast_overlay(&mut self, ctx: &egui::Context) {
        let Some((l, t, start)) = self.toast.clone() else { return };
        let e = start.elapsed().as_secs_f32();
        let a = ease_out((e / 0.22).min(1.0));
        let fade = ((6.0 - e) / 0.4).clamp(0.0, 1.0);
        egui::Area::new(egui::Id::new("toast"))
            .anchor(egui::Align2::RIGHT_BOTTOM, Vec2::new(-24.0, -22.0 + (1.0 - a) * 14.0))
            .order(egui::Order::Foreground)
            .interactable(true)
            .show(ctx, |ui| {
                ui.set_opacity(a.min(fade));
                egui::Frame::none()
                    .fill(SURFACE_HI)
                    .stroke(egui::Stroke::new(1.0, BORDER_HI))
                    .rounding(12.0)
                    .shadow(egui::epaint::Shadow { offset: Vec2::new(0.0, 10.0), blur: 30.0, spread: 0.0, color: Color32::from_black_alpha(140) })
                    .inner_margin(egui::Margin::symmetric(16.0, 12.0))
                    .show(ui, |ui| {
                        ui.set_max_width(400.0);
                        ui.horizontal_top(|ui| {
                            let icon = match l {
                                Level::Ok => ic::CHECK_CIRCLE,
                                Level::Err => ic::WARNING_CIRCLE,
                                Level::Warn => ic::WARNING,
                                Level::Info => ic::INFO,
                            };
                            ui.label(txt(icon, 17.0, l.color()));
                            ui.add_space(2.0);
                            ui.add(egui::Label::new(txt(&t, 13.5, TEXT)).wrap());
                        });
                    });
            });
    }

    // ----- Devices -----
    fn page_devices(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        ui.horizontal(|ui| {
            page_header(ui, "Android", "Plug in your phone, or bring it back over Wi-Fi. Full control.");
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if btn(ui, Kind::Secondary, Some(ic::ARROWS_CLOCKWISE), "Refresh").clicked() {
                    self.last_poll = Instant::now() - Duration::from_secs(10);
                    self.poll_devices(ctx);
                }
            });
        });
        ui.add_space(24.0);

        if !self.s.known.is_empty() {
            if self.hero_idx >= self.s.known.len() {
                self.hero_idx = 0;
            }
            let k = self.s.known[self.hero_idx].clone();
            let live = self.device_for_known(&k);
            section_label(ui, "Quick connect");
            hero(ui, live.is_some(), |ui| {
                ui.horizontal(|ui| {
                    phone_art(ui, live.is_some());
                    ui.add_space(14.0);
                    ui.vertical(|ui| {
                        ui.add_space(4.0);
                        ui.label(heading(&k.name, 21.0));
                        ui.add_space(2.0);
                        match &live {
                            Some(d) => {
                                ui.horizontal(|ui| {
                                    dot(ui, SUCCESS);
                                    ui.label(txt(if d.wireless() { "Connected over Wi-Fi" } else { "Connected by USB" }, 13.0, SUCCESS));
                                });
                            }
                            None => {
                                let how = if k.via_wifi && !k.last_addr.is_empty() {
                                    format!("Last seen {} on Wi-Fi · {}", ago(k.last_seen), k.last_addr)
                                } else {
                                    format!("Last seen {} by USB", ago(k.last_seen))
                                };
                                ui.label(txt(&how, 13.0, MUTED));
                            }
                        }
                        ui.add_space(14.0);
                        ui.horizontal(|ui| {
                            let busy = self.busy > 0;
                            match &live {
                                Some(d) => {
                                    if self.mirroring(&d.serial) {
                                        if btn_big(ui, Kind::Danger, Some(ic::STOP), "Stop mirroring").clicked() {
                                            let s = d.serial.clone();
                                            self.stop_mirror(&s);
                                        }
                                    } else if btn_big(ui, Kind::Primary, Some(ic::PLAY), "Mirror").clicked() {
                                        let (s, n) = (d.serial.clone(), d.name());
                                        self.start_mirror(&s, &n);
                                    }
                                    if !d.wireless()
                                        && btn_enabled(ui, !busy, Kind::Secondary, Some(ic::WIFI_HIGH), "Go wireless")
                                            .on_hover_text("Switch to Wi-Fi so you can unplug the cable.")
                                            .clicked()
                                    {
                                        let s = d.serial.clone();
                                        self.go_wireless(ctx, s);
                                    }
                                }
                                None => {
                                    if busy && self.busy_label == "Connecting" {
                                        btn_loading(ui, "Connecting");
                                    } else if btn_big_enabled(ui, !busy, Kind::Primary, Some(ic::ARROW_CLOCKWISE), "Connect again").clicked() {
                                        self.reconnect(ctx, k.clone(), false);
                                    }
                                    if btn_enabled(ui, !busy, Kind::Secondary, Some(ic::PLAY), "Connect & mirror").clicked() {
                                        self.reconnect(ctx, k.clone(), true);
                                    }
                                }
                            }
                        });
                    });
                });
                ui.add_space(18.0);
                divider(ui);
                ui.add_space(12.0);
                ui.horizontal(|ui| {
                    toggle(ui, &mut self.s.auto_reconnect);
                    ui.add_space(6.0);
                    ui.label(txt("Connect automatically when the app opens", 13.0, TEXT));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if link(ui, "Forget").on_hover_text("Remove this phone from Quick connect").clicked() {
                            let id = k.id.clone();
                            self.s.known.retain(|x| x.id != id);
                            self.hero_idx = 0;
                        }
                        if self.s.known.len() > 1 {
                            ui.add_space(10.0);
                            let mut idx = self.hero_idx;
                            egui::ComboBox::from_id_salt("known")
                                .width(160.0)
                                .selected_text(txt(&self.s.known[idx].name, 12.5, MUTED))
                                .show_ui(ui, |ui| {
                                    for (i, kk) in self.s.known.iter().enumerate() {
                                        ui.selectable_value(&mut idx, i, &kk.name);
                                    }
                                });
                            self.hero_idx = idx;
                        }
                    });
                });
            });
            ui.add_space(30.0);
        }

        let devices = self.devices.clone();
        section_label(ui, "Connected now");
        if devices.is_empty() {
            surface(ui, |ui| {
                ui.add_space(14.0);
                ui.vertical_centered(|ui| {
                    icon_tile(ui, ic::PLUGS, 54.0, MUTED);
                    ui.add_space(12.0);
                    ui.label(heading("No phone connected", 16.5));
                    ui.add_space(2.0);
                    ui.label(txt(
                        if self.s.known.is_empty() { "Three steps and you're in." } else { "Use Connect again above, or plug in with USB." },
                        13.0,
                        MUTED,
                    ));
                });
                if self.s.known.is_empty() {
                    ui.add_space(18.0);
                    let w = 380.0;
                    let pad = ((ui.available_width() - w) / 2.0).max(0.0);
                    for (i, step) in [
                        "Turn on USB debugging in Settings > Developer options.",
                        "Plug the phone in with a data cable.",
                        "Tap \"Allow\" on the phone (tick \"Always allow\").",
                    ]
                    .iter()
                    .enumerate()
                    {
                        ui.horizontal(|ui| {
                            ui.add_space(pad);
                            step_num(ui, i + 1);
                            ui.add_space(4.0);
                            ui.label(txt(step, 13.5, TEXT));
                        });
                        ui.add_space(8.0);
                    }
                }
                ui.add_space(14.0);
            });
            return;
        }
        surface_flush(ui, |ui| {
            let n = devices.len();
            for (i, d) in devices.iter().enumerate() {
                row(ui, |ui| {
                    icon_tile(ui, if d.wireless() { ic::WIFI_HIGH } else { ic::USB }, 38.0, if d.wireless() { INFO } else { ACCENT });
                    ui.add_space(6.0);
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 2.0;
                        ui.horizontal(|ui| {
                            ui.label(semi(&d.name(), 14.5, TEXT));
                            if self.mirroring(&d.serial) {
                                pill(ui, "Mirroring", ACCENT);
                            }
                        });
                        let sub = if d.wireless() { format!("Wi-Fi · {}", d.serial) } else { format!("USB · {}", d.serial) };
                        ui.label(txt(&sub, 12.0, FAINT));
                    });
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| match d.state.as_str() {
                        "device" => {
                            if self.mirroring(&d.serial) {
                                if btn(ui, Kind::Danger, Some(ic::STOP), "Stop").clicked() {
                                    self.stop_mirror(&d.serial);
                                }
                            } else if btn(ui, Kind::Primary, Some(ic::PLAY), "Mirror").clicked() {
                                self.start_mirror(&d.serial, &d.name());
                            }
                            if d.wireless() {
                                if btn(ui, Kind::Ghost, Some(ic::LINK_BREAK), "Disconnect").clicked() {
                                    self.disconnect(ctx, d.serial.clone());
                                }
                            } else if btn_enabled(ui, self.busy == 0, Kind::Ghost, Some(ic::WIFI_HIGH), "Go wireless")
                                .on_hover_text("Switch to Wi-Fi so you can unplug the cable.")
                                .clicked()
                            {
                                self.go_wireless(ctx, d.serial.clone());
                            }
                        }
                        "unauthorized" => pill(ui, "Tap \"Allow\" on your phone", WARN),
                        "offline" => {
                            if d.wireless() && btn(ui, Kind::Ghost, Some(ic::X), "Remove").clicked() {
                                self.disconnect(ctx, d.serial.clone());
                            }
                            pill(ui, "Offline", DANGER);
                        }
                        other => pill(ui, other, WARN),
                    });
                });
                if i + 1 < n {
                    divider(ui);
                }
            }
        });
    }

    // ----- iPhone -----
    fn page_iphone(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        page_header(ui, "iPhone", "See your iPhone or iPad screen on this PC with AirPlay.");
        ui.add_space(24.0);
        if !self.ios.engine_ok {
            self.download_card(
                ui,
                ctx,
                setup::IPHONE,
                "Add iPhone support",
                "The AirPlay receiver is a separate download, so Android-only PCs stay small. It's needed once.",
            );
            return;
        }
        let st = self.ios.status;
        let on = st != IosStatus::Off;
        section_label(ui, "AirPlay receiver");
        hero(ui, st == IosStatus::Mirroring, |ui| {
            ui.horizontal(|ui| {
                iphone_art(ui, st == IosStatus::Mirroring, on);
                ui.add_space(14.0);
                ui.vertical(|ui| {
                    ui.add_space(4.0);
                    ui.label(heading(if on { &self.s.ios_name } else { "Receiver is off" }, 21.0));
                    ui.add_space(2.0);
                    let (c, t) = match st {
                        IosStatus::Off => (FAINT, "Turn it on, then pick this PC from your iPhone.".to_string()),
                        IosStatus::Starting => (INFO, "Starting...".to_string()),
                        IosStatus::Waiting => (INFO, "Waiting for your iPhone".to_string()),
                        IosStatus::Connected => (WARN, "iPhone connecting...".to_string()),
                        IosStatus::Mirroring => (
                            SUCCESS,
                            if self.ios.client.is_empty() { "Mirroring now".to_string() } else { format!("Mirroring {}", self.ios.client) },
                        ),
                    };
                    ui.horizontal(|ui| {
                        if matches!(st, IosStatus::Starting | IosStatus::Connected) {
                            ui.add(egui::Spinner::new().size(12.0).color(c));
                        } else if on {
                            pulse_dot(ui, c);
                        }
                        ui.label(txt(&t, 13.0, if on { c } else { MUTED }));
                    });
                    ui.add_space(14.0);
                    ui.horizontal(|ui| {
                        if on {
                            if btn_big(ui, Kind::Danger, Some(ic::STOP), "Stop receiver").clicked() {
                                self.stop_ios();
                            }
                        } else if btn_big(ui, Kind::Primary, Some(ic::SCREENCAST), "Start receiver").clicked() {
                            self.start_ios();
                        }
                    });
                });
                if on && !self.ios.pin.is_empty() {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        pin_box(ui, &self.ios.pin);
                    });
                }
            });
            ui.add_space(18.0);
            divider(ui);
            ui.add_space(12.0);
            ui.horizontal(|ui| {
                toggle(ui, &mut self.s.ios_autostart);
                ui.add_space(6.0);
                ui.label(txt("Start the receiver when the app opens", 13.0, TEXT));
            });
        });
        ui.add_space(30.0);

        section_label(ui, "How to connect");
        surface(ui, |ui| {
            let name = self.s.ios_name.clone();
            let steps = [
                "Connect the iPhone to the same Wi-Fi as this PC.".to_string(),
                "Open Control Center (swipe down from the top-right corner).".to_string(),
                "Tap Screen Mirroring and pick:".to_string(),
            ];
            for (i, st) in steps.iter().enumerate() {
                ui.horizontal(|ui| {
                    step_num(ui, i + 1);
                    ui.add_space(4.0);
                    ui.label(txt(st, 13.5, TEXT));
                    if i == 2 {
                        ui.label(semi(&name, 13.5, TEXT));
                    }
                });
                ui.add_space(6.0);
            }
            if self.s.ios_pin {
                ui.horizontal(|ui| {
                    step_num(ui, 4);
                    ui.add_space(4.0);
                    ui.label(txt("Type the 4-digit code shown on this page.", 13.5, TEXT));
                });
                ui.add_space(6.0);
            }
            ui.add_space(8.0);
            tip(
                ui,
                ic::INFO,
                "View only: Apple doesn't let Windows PCs control an iPhone. The first time, Windows may ask to let the receiver use the network. Click Allow.",
            );
        });
        ui.add_space(30.0);

        section_label(ui, "Receiver settings");
        let before = (self.s.ios_name.clone(), self.s.ios_res, self.s.ios_fps, self.s.ios_smooth, self.s.ios_audio, self.s.ios_fullscreen, self.s.ios_pin);
        surface_flush(ui, |ui| {
            setting_row(ui, "Name", "What your iPhone shows in Screen Mirroring.", |ui| {
                text_input(ui, &mut self.s.ios_name, "Rusty Mirror", 240.0);
            });
            divider(ui);
            setting_row(ui, "Resolution", "720p is lighter on slow Wi-Fi.", |ui| {
                segmented(ui, &mut self.s.ios_res, &[(1080, "1080p"), (720, "720p")]);
            });
            divider(ui);
            setting_row(ui, "Frame rate", "60 is smoother, 30 uses less power.", |ui| {
                segmented(ui, &mut self.s.ios_fps, &[(30, "30"), (60, "60")]);
            });
            divider(ui);
            setting_row(ui, "Playback", "Smooth keeps sound and picture in sync", |ui| {
                segmented(ui, &mut self.s.ios_smooth, &[(1, "Lowest delay"), (2, "Smooth")]);
            });
            divider(ui);
            toggle_row(ui, "iPhone sound on PC", "Plays the iPhone's audio on this PC.", &mut self.s.ios_audio);
            divider(ui);
            toggle_row(ui, "Start fullscreen", "Alt+Enter switches fullscreen on and off.", &mut self.s.ios_fullscreen);
            divider(ui);
            toggle_row(ui, "Ask for a code", "Only people who can see this screen can connect.", &mut self.s.ios_pin);
        });
        let after = (self.s.ios_name.clone(), self.s.ios_res, self.s.ios_fps, self.s.ios_smooth, self.s.ios_audio, self.s.ios_fullscreen, self.s.ios_pin);
        if before != after && on {
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                ui.label(txt("Restart the receiver to use the new settings.", 12.5, WARN));
            });
        }
        ui.add_space(10.0);
        if on && btn(ui, Kind::Ghost, Some(ic::ARROW_CLOCKWISE), "Restart receiver").clicked() {
            self.stop_ios();
            self.start_ios();
        }
    }

    // ----- Wireless -----
    fn page_wireless(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        page_header(ui, "Wireless", "Your phone and this PC need to be on the same network.");
        ui.add_space(24.0);
        tip(ui, ic::LIGHTBULB, "Easiest: plug the phone in once and press Go wireless on the Android page. After that, Connect again brings it back in one click.");
        ui.add_space(28.0);

        // ---- phones on this network ----
        if self.scan.is_none() && !self.scanning && self.adb_ready {
            self.start_scan(ctx);
        }
        ui.horizontal(|ui| {
            section_label(ui, "Phones on this network");
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if self.scanning {
                    ui.add(egui::Spinner::new().size(14.0).color(MUTED));
                    ui.label(txt("Scanning", 12.5, FAINT));
                } else if btn(ui, Kind::Ghost, Some(ic::ARROWS_CLOCKWISE), "Scan again").clicked() {
                    self.start_scan(ctx);
                }
            });
        });
        let connected: Vec<String> = self.devices.iter().map(|d| d.serial.clone()).collect();
        let found = self.scan.clone().unwrap_or_default();
        surface_flush(ui, |ui| {
            if found.is_empty() {
                row(ui, |ui| {
                    ui.label(txt(
                        if self.scanning { "Looking for phones with Wi-Fi debugging on..." } else { "No phones found. Turn on Wireless debugging on the phone, or pair with the QR code below" },
                        13.0,
                        MUTED,
                    ));
                });
            }
            for (i, f) in found.iter().enumerate() {
                if i > 0 {
                    divider(ui);
                }
                let known_name = f
                    .serial
                    .as_ref()
                    .and_then(|sr| self.s.known.iter().find(|k| &k.id == sr).map(|k| k.name.clone()))
                    .or_else(|| self.s.known.iter().find(|k| k.last_addr == f.addr).map(|k| k.name.clone()));
                let is_conn = connected.iter().any(|c| c == &f.addr);
                row(ui, |ui| {
                    icon_tile(ui, ic::WIFI_HIGH, 36.0, ACCENT);
                    ui.add_space(4.0);
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 2.0;
                        ui.label(semi(known_name.as_deref().unwrap_or(&f.label), 14.0, TEXT));
                        let kind = if f.tls { "Wireless debugging" } else { "Wi-Fi adb" };
                        ui.label(txt(&format!("{kind} · {}", f.addr), 12.5, FAINT));
                    });
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if is_conn {
                            pill(ui, "Connected", SUCCESS);
                        } else if btn_enabled(ui, self.busy == 0, Kind::Secondary, Some(ic::PLUGS_CONNECTED), "Connect").clicked() {
                            self.connect_ip(ctx, f.addr.clone());
                        }
                    });
                });
            }
        });
        ui.add_space(30.0);

        // ---- QR pairing ----
        if self.qr.is_none() && self.adb_ready && std::env::var("RM_TEST_QR").is_ok() {
            self.start_qr(ctx);
        }
        section_label(ui, "Pair with a QR code · Android 11+");
        surface(ui, |ui| {
            ui.horizontal_top(|ui| {
                let size = 168.0;
                let (rect, _) = ui.allocate_exact_size(Vec2::splat(size), egui::Sense::hover());
                let p = ui.painter();
                p.rect_filled(rect, 12.0, Color32::from_rgb(245, 245, 245));
                match &self.qr {
                    Some(q) if !q.done.load(std::sync::atomic::Ordering::Relaxed) => {
                        if let Ok(code) = qrcode::QrCode::new(q.payload().as_bytes()) {
                            let w = code.width();
                            let cells = code.to_colors();
                            let inner = rect.shrink(12.0);
                            let m = inner.width() / w as f32;
                            for (i, c) in cells.iter().enumerate() {
                                if *c == qrcode::Color::Dark {
                                    let x = inner.left() + (i % w) as f32 * m;
                                    let y = inner.top() + (i / w) as f32 * m;
                                    p.rect_filled(egui::Rect::from_min_size(egui::pos2(x, y), Vec2::splat(m + 0.4)), 0.0, Color32::from_rgb(20, 20, 21));
                                }
                            }
                        }
                    }
                    _ => {
                        p.text(rect.center(), egui::Align2::CENTER_CENTER, ic::QR_CODE, egui::FontId::proportional(56.0), Color32::from_rgb(190, 190, 192));
                    }
                }
                ui.add_space(20.0);
                ui.vertical(|ui| {
                    for (i, st) in [
                        "On the phone: Developer options > Wireless debugging, turn it on",
                        "Tap \"Pair device with QR code\"",
                        "Scan this code. Rusty Mirror pairs and connects by itself",
                    ]
                    .iter()
                    .enumerate()
                    {
                        ui.horizontal(|ui| {
                            step_num(ui, i + 1);
                            ui.add_space(4.0);
                            ui.add(egui::Label::new(txt(st, 13.5, TEXT)).wrap());
                        });
                        ui.add_space(4.0);
                    }
                    ui.add_space(10.0);
                    match &self.qr {
                        Some(q) => {
                            let st = q.status.lock().unwrap().clone();
                            let failed = q.done.load(std::sync::atomic::Ordering::Relaxed);
                            ui.horizontal(|ui| {
                                if failed {
                                    dot(ui, DANGER);
                                } else {
                                    ui.add(egui::Spinner::new().size(12.0).color(MUTED));
                                }
                                ui.label(txt(&st, 13.0, if failed { DANGER } else { MUTED }));
                            });
                            ui.add_space(8.0);
                            if btn_enabled(ui, self.adb_ready, Kind::Secondary, Some(ic::ARROWS_CLOCKWISE), "New code").clicked() {
                                self.start_qr(ctx);
                            }
                            ctx.request_repaint_after(Duration::from_millis(300));
                        }
                        None => {
                            if btn_enabled(ui, self.adb_ready, Kind::Primary, Some(ic::QR_CODE), "Show QR code").clicked() {
                                self.start_qr(ctx);
                            }
                        }
                    }
                });
            });
        });
        ui.add_space(30.0);

        section_label(ui, "Connect by address");
        surface(ui, |ui| {
            ui.label(semi("Phone IP address", 14.0, TEXT));
            ui.add_space(2.0);
            ui.label(txt("On the phone: Settings > About phone > Status. Port 5555 is used if you leave it out.", 12.5, MUTED));
            ui.add_space(12.0);
            ui.horizontal(|ui| {
                let r = text_input(ui, &mut self.ip_input, "192.168.0.105:5555", 280.0);
                let enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                if btn_enabled(ui, self.busy == 0, Kind::Primary, Some(ic::PLUGS_CONNECTED), "Connect").clicked() || (enter && self.busy == 0) {
                    let a = self.ip_input.clone();
                    self.connect_ip(ctx, a);
                }
            });
            if !self.s.recent_ips.is_empty() {
                ui.add_space(14.0);
                ui.horizontal_wrapped(|ui| {
                    ui.label(txt("Recent", 12.0, FAINT));
                    ui.add_space(4.0);
                    for ip in self.s.recent_ips.clone() {
                        if chip(ui, &ip).clicked() && self.busy == 0 {
                            self.ip_input = ip.clone();
                            self.connect_ip(ctx, ip);
                        }
                    }
                });
            }
        });
        ui.add_space(30.0);

        section_label(ui, "Pair with a code · Android 11+");
        surface(ui, |ui| {
            for (i, s) in [
                "On the phone open Developer options > Wireless debugging and turn it on.",
                "Tap \"Pair device with pairing code\".",
                "Type the IP:port and the 6-digit code it shows, then press Pair.",
            ]
            .iter()
            .enumerate()
            {
                ui.horizontal(|ui| {
                    step_num(ui, i + 1);
                    ui.add_space(4.0);
                    ui.label(txt(s, 13.5, TEXT));
                });
                ui.add_space(6.0);
            }
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                text_input(ui, &mut self.pair_addr, "IP:port", 200.0);
                text_input(ui, &mut self.pair_code, "Code", 90.0);
                if btn_enabled(ui, self.busy == 0, Kind::Secondary, Some(ic::LINK), "Pair").clicked() {
                    self.pair(ctx);
                }
            });
            ui.add_space(10.0);
            ui.label(txt(
                "After pairing, connect with the IP:port on the main Wireless debugging screen (it's different from the pairing one).",
                12.0,
                FAINT,
            ));
        });
    }

    // ----- Settings -----
    fn page_settings(&mut self, ui: &mut egui::Ui) {
        page_header(ui, "Mirror settings", "Changes apply the next time you press Mirror.");
        ui.add_space(24.0);
        section_label(ui, "Video");
        surface_flush(ui, |ui| {
            setting_row(ui, "Resolution", "Lower is smoother on slow Wi-Fi.", |ui| {
                segmented(ui, &mut self.s.max_size, &[(0, "Native"), (1920, "1920"), (1600, "1600"), (1280, "1280"), (1024, "1024")]);
            });
            divider(ui);
            setting_row(ui, "Frame rate", "Higher feels smoother, uses more battery.", |ui| {
                segmented(ui, &mut self.s.fps, &[(0, "Phone's max"), (30, "30"), (60, "60"), (90, "90"), (120, "120")]);
            });
            divider(ui);
            setting_row(ui, "Playback", "Auto syncs to your monitor and smooths Wi-Fi", |ui| {
                segmented(ui, &mut self.s.buffer, &[(0, "Auto"), (1, "Lowest delay"), (2, "Smooth")]);
            });
            divider(ui);
            setting_row(ui, "Codec", "H.265 looks sharper on Wi-Fi; older phones may not support it", |ui| {
                segmented(ui, &mut self.s.codec, &[(0, "H.264"), (1, "H.265")]);
            });
            divider(ui);
            let q = format!("{} Mbps · 8 is a good default", self.s.bitrate);
            setting_row(ui, "Quality", &q, |ui| {
                ui.spacing_mut().slider_width = 200.0;
                ui.spacing_mut().interact_size.y = 16.0;
                ui.add(egui::Slider::new(&mut self.s.bitrate, 2..=32).show_value(false));
            });
        });
        ui.add_space(30.0);
        section_label(ui, "Phone");
        surface_flush(ui, |ui| {
            let s = &mut self.s;
            toggle_row(ui, "Phone sound on PC", "Plays the phone's audio on this PC. Needs Android 11+.", &mut s.audio);
            divider(ui);
            toggle_row(ui, "Turn phone screen off", "The phone stays dark while you use it from here.", &mut s.screen_off);
            divider(ui);
            toggle_row(ui, "Keep phone awake", "Stops the phone sleeping while it's plugged in.", &mut s.stay_awake);
            divider(ui);
            toggle_row(ui, "Lock phone when I close", "Turns the phone screen off when the window closes.", &mut s.lock_on_close);
            divider(ui);
            toggle_row(ui, "Show touches", "Draws a dot where you tap. Handy for recordings.", &mut s.show_touches);
            divider(ui);
            toggle_row(ui, "View only", "Watch the phone without controlling it.", &mut s.view_only);
        });
        ui.add_space(30.0);
        section_label(ui, "Window & recording");
        surface_flush(ui, |ui| {
            toggle_row(ui, "Always on top", "Keeps the phone window above other windows.", &mut self.s.on_top);
            divider(ui);
            toggle_row(ui, "Start fullscreen", "Press Alt+F to leave fullscreen.", &mut self.s.fullscreen);
            divider(ui);
            setting_row(ui, "Record to video", "Saves an MP4 in Videos\\Rusty Mirror.", |ui| {
                toggle(ui, &mut self.s.record);
                ui.add_space(8.0);
                if btn(ui, Kind::Ghost, Some(ic::FOLDER_OPEN), "Open folder").clicked() {
                    let d = record_dir();
                    let _ = std::fs::create_dir_all(&d);
                    let mut c = Command::new(if cfg!(windows) { "explorer" } else { "xdg-open" });
                    c.arg(&d);
                    let _ = c.spawn();
                }
            });
        });
        ui.add_space(18.0);
        if btn(ui, Kind::Ghost, Some(ic::ARROW_COUNTER_CLOCKWISE), "Reset to defaults").clicked() {
            let keep = self.s.clone();
            self.s = Settings::default();
            self.s.last_ip = keep.last_ip;
            self.s.pair_addr = keep.pair_addr;
            self.s.recent_ips = keep.recent_ips;
            self.s.known = keep.known;
            self.s.auto_reconnect = keep.auto_reconnect;
        }
    }

    // ----- Shortcuts -----
    fn page_shortcuts(&mut self, ui: &mut egui::Ui) {
        page_header(ui, "Shortcuts", "Use these inside the phone window.");
        ui.add_space(24.0);
        let groups: [(&str, &[(&[&str], &str)]); 3] = [
            (
                "Mouse",
                &[
                    (&["Right-click"], "Back, or wake the screen"),
                    (&["Middle-click"], "Home"),
                    (&["Ctrl", "Drag"], "Pinch to zoom"),
                    (&["Drop a file"], "APKs install, other files go to Download"),
                ],
            ),
            (
                "Phone buttons",
                &[
                    (&["Alt", "H"], "Home"),
                    (&["Alt", "B"], "Back"),
                    (&["Alt", "S"], "Recent apps"),
                    (&["Alt", "P"], "Power button"),
                    (&["Alt", "↑"], "Volume up"),
                    (&["Alt", "↓"], "Volume down"),
                    (&["Alt", "N"], "Notifications"),
                ],
            ),
            (
                "Window & screen",
                &[
                    (&["Alt", "O"], "Phone screen off, keep mirroring"),
                    (&["Alt", "Shift", "O"], "Phone screen back on"),
                    (&["Alt", "R"], "Rotate phone"),
                    (&["Alt", "F"], "Fullscreen"),
                    (&["Alt", "W"], "Remove black borders"),
                    (&["Alt", "V"], "Paste PC clipboard on the phone"),
                    (&["Alt", "Q"], "Close the mirror"),
                ],
            ),
        ];
        for (g, items) in groups {
            section_label(ui, g);
            surface_flush(ui, |ui| {
                let n = items.len();
                for (i, (keys, what)) in items.iter().enumerate() {
                    row_compact(ui, |ui| {
                        ui.label(txt(what, 13.5, TEXT));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            for (j, k) in keys.iter().rev().enumerate() {
                                if j > 0 {
                                    ui.label(txt("+", 11.5, FAINT));
                                }
                                keycap(ui, k);
                            }
                        });
                    });
                    if i + 1 < n {
                        divider(ui);
                    }
                }
            });
            ui.add_space(28.0);
        }
    }

    // ----- Activity -----
    fn page_activity(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            page_header(ui, "Activity", "What the app and your phone have been up to.");
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if btn(ui, Kind::Secondary, Some(ic::TRASH), "Clear").clicked() {
                    self.log.clear();
                }
                if btn(ui, Kind::Ghost, Some(ic::COPY), "Copy all").clicked() {
                    let all: Vec<String> = self.log.iter().map(|(_, t)| t.clone()).collect();
                    ui.ctx().copy_text(all.join("\n"));
                    self.toast(Level::Ok, "Copied to clipboard.".into());
                }
            });
        });
        ui.add_space(24.0);
        surface(ui, |ui| {
            if self.log.is_empty() {
                ui.label(txt("Nothing yet.", 13.0, FAINT));
            }
            for (l, t) in self.log.iter().rev() {
                ui.horizontal_top(|ui| {
                    ui.add_space(2.0);
                    dot(ui, l.color());
                    ui.add(egui::Label::new(egui::RichText::new(t).monospace().size(12.0).color(if *l == Level::Info { MUTED } else { TEXT })).wrap());
                });
                ui.add_space(2.0);
            }
        });
    }
}

fn main() -> eframe::Result<()> {
    let icon = egui::IconData { rgba: include_bytes!("../icon64.rgba").to_vec(), width: 64, height: 64 };
    let opts = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Rusty Mirror")
            .with_inner_size([1000.0, 720.0])
            .with_min_inner_size([840.0, 560.0])
            .with_icon(std::sync::Arc::new(icon)),
        ..Default::default()
    };
    setup::kill_children_on_exit();
    eframe::run_native("Rusty Mirror", opts, Box::new(|cc| Ok(Box::new(App::new(cc)))))
}

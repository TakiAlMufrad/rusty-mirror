//! Finding phones on the local network, and QR-code pairing (Android 11+ Wireless debugging).

use std::net::{Ipv4Addr, SocketAddr, TcpStream, UdpSocket};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[derive(Clone, Debug, PartialEq)]
pub struct Found {
    /// What to show: the device serial from mDNS, or the IP for a port-5555 hit
    pub label: String,
    /// host:port to `adb connect`
    pub addr: String,
    /// true = Wireless debugging (Android 11+), false = classic `adb tcpip 5555`
    pub tls: bool,
    pub serial: Option<String>,
}

/// Our own mDNS listener (all network adapters), started once and kept running so it
/// builds a live picture of phones announcing Wireless debugging. adb's built-in mDNS is
/// unreliable on Windows (VPN adapters, missing firewall rule), so we don't depend on it.
fn browser() -> &'static Mutex<Vec<(String, String, String, Instant)>> {
    static SEEN: std::sync::OnceLock<Mutex<Vec<(String, String, String, Instant)>>> = std::sync::OnceLock::new();
    SEEN.get_or_init(|| {
        if let Ok(d) = mdns_sd::ServiceDaemon::new() {
            for ty in ["_adb-tls-pairing._tcp.local.", "_adb-tls-connect._tcp.local.", "_adb._tcp.local."] {
                if let Ok(rx) = d.browse(ty) {
                    let svc = ty.trim_end_matches(".local.").to_string();
                    std::thread::spawn(move || {
                        while let Ok(ev) = rx.recv() {
                            match ev {
                                mdns_sd::ServiceEvent::ServiceResolved(info) => {
                                    let inst = info.get_fullname().split('.').next().unwrap_or("").to_string();
                                    let port = info.get_port();
                                    for ip in info.get_addresses() {
                                        if let std::net::IpAddr::V4(v4) = ip {
                                            let addr = format!("{v4}:{port}");
                                            let mut seen = browser().lock().unwrap();
                                            seen.retain(|(i, s, _, _)| !(i == &inst && s == &svc));
                                            seen.push((inst.clone(), svc.clone(), addr, Instant::now()));
                                        }
                                    }
                                }
                                mdns_sd::ServiceEvent::ServiceRemoved(_, full) => {
                                    let inst = full.split('.').next().unwrap_or("").to_string();
                                    browser().lock().unwrap().retain(|(i, s, _, _)| !(i == &inst && s == &svc));
                                }
                                _ => {}
                            }
                        }
                    });
                }
            }
            std::mem::forget(d); // keep the daemon alive for the whole run
        }
        Mutex::new(Vec::new())
    })
}

/// Start listening early (call at startup) so results are ready when the user looks.
pub fn start_listening() {
    let _ = browser();
}

/// (instance, service, addr) from our own listener plus `adb mdns services`.
pub fn mdns_services() -> Vec<(String, String, String)> {
    let mut v: Vec<(String, String, String)> = browser()
        .lock()
        .unwrap()
        .iter()
        .filter(|(_, _, _, t)| t.elapsed() < Duration::from_secs(600))
        .map(|(i, s, a, _)| (i.clone(), s.clone(), a.clone()))
        .collect();
    let (_, out) = crate::adb(&["mdns", "services"], Duration::from_secs(6));
    for l in out.lines() {
        let p: Vec<&str> = l.split_whitespace().collect();
        if p.len() >= 3 && p[1].starts_with("_adb") && p[2].contains(':') {
            let e = (p[0].to_string(), p[1].trim_end_matches('.').to_string(), p[2].to_string());
            if !v.iter().any(|x| x.0 == e.0 && x.1 == e.1) {
                v.push(e);
            }
        }
    }
    v
}

/// Wireless debugging picks a random port. If mDNS can't see it, find it by trying the
/// ports Android uses on that phone (closed ports answer instantly on a LAN).
pub fn find_adb_port(host: &str) -> Vec<String> {
    let Ok(ip) = host.parse::<Ipv4Addr>() else { return Vec::new() };
    let open = Arc::new(Mutex::new(Vec::new()));
    let ports: Vec<u16> = (30000..=50000).collect();
    let mut hs = Vec::new();
    for chunk in ports.chunks(80) {
        let chunk = chunk.to_vec();
        let open = open.clone();
        hs.push(std::thread::spawn(move || {
            for p in chunk {
                if TcpStream::connect_timeout(&SocketAddr::from((ip, p)), Duration::from_millis(250)).is_ok() {
                    open.lock().unwrap().push(format!("{ip}:{p}"));
                }
            }
        }));
    }
    for h in hs {
        let _ = h.join();
    }
    let v = open.lock().unwrap().clone();
    v
}

/// After pairing: connect to the phone at `host`, by mDNS first, then by port search.
pub fn connect_after_pair(host: &str, status: &dyn Fn(&str)) -> Option<String> {
    let until = Instant::now() + Duration::from_secs(8);
    while Instant::now() < until {
        if let Some((_, _, a)) = mdns_services().into_iter().find(|(_, s, a)| s.starts_with("_adb-tls-connect") && a.starts_with(&format!("{host}:"))) {
            if crate::try_connect(&a).is_ok() {
                return Some(a);
            }
        }
        std::thread::sleep(Duration::from_millis(800));
    }
    status("Looking for the phone's connection port...");
    for a in find_adb_port(host) {
        if crate::try_connect(&a).is_ok() {
            return Some(a);
        }
    }
    None
}

/// "adb-R58N12ABCD-xYz12" -> "R58N12ABCD"
pub fn serial_from_instance(inst: &str) -> Option<String> {
    let s = inst.strip_prefix("adb-")?;
    let s = s.rsplit_once('-').map(|(a, _)| a).unwrap_or(s);
    if s.is_empty() { None } else { Some(s.to_string()) }
}

/// The PC's LAN address (the interface that routes to the internet). Sends no packets.
pub fn local_ipv4() -> Option<Ipv4Addr> {
    let s = UdpSocket::bind("0.0.0.0:0").ok()?;
    s.connect("192.168.255.255:9").or_else(|_| s.connect("8.8.8.8:53")).ok()?;
    match s.local_addr().ok()? {
        SocketAddr::V4(a) if !a.ip().is_loopback() && !a.ip().is_unspecified() => Some(*a.ip()),
        _ => None,
    }
}

/// Phones with Wireless debugging on (mDNS) plus anything answering on adb's port 5555 in this /24.
pub fn scan() -> Vec<Found> {
    let mut found: Vec<Found> = Vec::new();
    let mdns = std::thread::spawn(mdns_services);

    if let Some(me) = local_ipv4() {
        let o = me.octets();
        let hits = Arc::new(Mutex::new(Vec::new()));
        let mut handles = Vec::new();
        for chunk in (1u8..=254).collect::<Vec<_>>().chunks(16) {
            let chunk = chunk.to_vec();
            let hits = hits.clone();
            handles.push(std::thread::spawn(move || {
                for h in chunk {
                    if h == o[3] {
                        continue;
                    }
                    let ip = Ipv4Addr::new(o[0], o[1], o[2], h);
                    if TcpStream::connect_timeout(&SocketAddr::from((ip, 5555)), Duration::from_millis(300)).is_ok() {
                        hits.lock().unwrap().push(ip);
                    }
                }
            }));
        }
        for h in handles {
            let _ = h.join();
        }
        let mut ips = hits.lock().unwrap().clone();
        ips.sort();
        for ip in ips {
            found.push(Found { label: ip.to_string(), addr: format!("{ip}:5555"), tls: false, serial: None });
        }
    }

    for (inst, svc, addr) in mdns.join().unwrap_or_default() {
        if svc.starts_with("_adb-tls-connect") && !found.iter().any(|f| f.addr == addr) {
            let serial = serial_from_instance(&inst);
            found.push(Found { label: serial.clone().unwrap_or(inst), addr, tls: true, serial });
        }
    }
    found
}

pub struct QrPair {
    pub name: String,
    pub pass: String,
    pub started: Instant,
    pub status: Arc<Mutex<String>>,
    pub done: Arc<AtomicBool>,
    pub stop: Arc<AtomicBool>,
}

fn rand_token(n: usize, alphabet: &[u8]) -> String {
    // seeded from the clock and a stack address: plenty for a one-time pairing code
    let mut x = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos() as u64).unwrap_or(1)
        ^ (&n as *const usize as u64).rotate_left(17);
    (0..n)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            alphabet[(x % alphabet.len() as u64) as usize] as char
        })
        .collect()
}

impl QrPair {
    pub fn new() -> Self {
        QrPair {
            name: format!("rusty-{}", rand_token(6, b"abcdefghijkmnpqrstuvwxyz23456789")),
            pass: rand_token(10, b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789"),
            started: Instant::now(),
            status: Arc::new(Mutex::new("Waiting for your phone to scan the code".into())),
            done: Arc::new(AtomicBool::new(false)),
            stop: Arc::new(AtomicBool::new(false)),
        }
    }
    /// The text Android's "Pair device with QR code" scanner expects.
    pub fn payload(&self) -> String {
        format!("WIFI:T:ADB;S:{};P:{};;", self.name, self.pass)
    }
}

/// Runs until paired, stopped or 3 minutes pass. Returns the address it connected to.
pub fn qr_worker(name: String, pass: String, status: Arc<Mutex<String>>, stop: Arc<AtomicBool>) -> Result<String, String> {
    let set = |t: &str| *status.lock().unwrap() = t.to_string();
    let start = Instant::now();
    let deadline = start + Duration::from_secs(180);
    let mut pair_addr = None;
    let mut hinted = false;
    while Instant::now() < deadline && !stop.load(Ordering::Relaxed) {
        if let Some((_, _, addr)) = mdns_services().into_iter().find(|(i, s, _)| i == &name && s.starts_with("_adb-tls-pairing")) {
            pair_addr = Some(addr);
            break;
        }
        if !hinted && start.elapsed() > Duration::from_secs(25) {
            hinted = true;
            set("Still waiting. Phone and PC must be on the same Wi-Fi; if Windows asked about network access, allow it");
        }
        std::thread::sleep(Duration::from_millis(700));
    }
    if stop.load(Ordering::Relaxed) {
        return Err(String::new());
    }
    let Some(addr) = pair_addr else { return Err("Couldn't see your phone on the network. Try Pair with a code below, or set your network to Private in Windows".into()) };
    set("Phone found, pairing...");
    let mut out = String::new();
    for _ in 0..3 {
        let (_, o) = crate::adb(&["pair", &addr, &pass], Duration::from_secs(20));
        out = o;
        if out.to_lowercase().contains("successfully paired") {
            break;
        }
        std::thread::sleep(Duration::from_millis(800));
    }
    if !out.to_lowercase().contains("successfully paired") {
        return Err(format!("Pairing failed: {}", out.trim()));
    }
    set("Paired, connecting...");
    let host = addr.rsplit_once(':').map(|(h, _)| h.to_string()).unwrap_or_default();
    match connect_after_pair(&host, &set) {
        Some(a) => Ok(a),
        None => Err("Paired, but couldn't connect. Keep Wireless debugging open on the phone and press Scan again above".into()),
    }
}

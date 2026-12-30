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

/// One `adb mdns services` line: (instance, service, addr)
pub fn mdns_services() -> Vec<(String, String, String)> {
    let (_, out) = crate::adb(&["mdns", "services"], Duration::from_secs(6));
    out.lines()
        .filter_map(|l| {
            let p: Vec<&str> = l.split_whitespace().collect();
            if p.len() >= 3 && p[1].starts_with("_adb") && p[2].contains(':') {
                Some((p[0].to_string(), p[1].trim_end_matches('.').to_string(), p[2].to_string()))
            } else {
                None
            }
        })
        .collect()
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
    let deadline = Instant::now() + Duration::from_secs(180);
    let mut pair_addr = None;
    while Instant::now() < deadline && !stop.load(Ordering::Relaxed) {
        if let Some((_, _, addr)) = mdns_services().into_iter().find(|(i, s, _)| i == &name && s.starts_with("_adb-tls-pairing")) {
            pair_addr = Some(addr);
            break;
        }
        std::thread::sleep(Duration::from_millis(1200));
    }
    if stop.load(Ordering::Relaxed) {
        return Err(String::new());
    }
    let Some(addr) = pair_addr else { return Err("The code expired. Make a new one and scan again.".into()) };
    set("Phone found, pairing...");
    let (_, out) = crate::adb(&["pair", &addr, &pass], Duration::from_secs(20));
    if !out.to_lowercase().contains("successfully paired") {
        return Err(format!("Pairing failed: {}", out.trim()));
    }
    set("Paired, connecting...");
    let host = addr.rsplit_once(':').map(|(h, _)| h.to_string()).unwrap_or_default();
    let until = Instant::now() + Duration::from_secs(20);
    while Instant::now() < until {
        if let Some((_, _, a)) = mdns_services().into_iter().find(|(_, s, a)| s.starts_with("_adb-tls-connect") && a.starts_with(&format!("{host}:"))) {
            if crate::try_connect(&a).is_ok() {
                return Ok(a);
            }
        }
        std::thread::sleep(Duration::from_millis(1000));
    }
    // adb often connects paired phones by itself
    Ok(String::new())
}

//! OpenDeck as a **stemd client**: stems for the loaded track from a stemd
//! server on the network (another OpenDeck, or stemd itself, e.g. with
//! CUDA on a desktop GPU), through stemd's **sessions** API, so the stems
//! under the playhead arrive first instead of after the whole track.
//! Design: `docs/design/stemd-server.md` ("OpenDeck as a client").
//!
//! The server is `OPENDECK_STEMD_SERVER=host[:port]`, else the first
//! `_stemd._tcp` found over mDNS that isn't this device.  `OPENDECK_STEMD_CLIENT=0`
//! turns the client off.  It speaks stemd's protocol 2 (`/v2`, stemd 0.3.0
//! on) when the server does, else protocol 1 (`/v1`: stemd 0.2.0, and
//! OpenDeck's own server).
//!
//! Flow: open a session for the track at 44.1 kHz, put the window on the
//! playhead, upload the track (the stretch at the playhead first), then
//! read ready ranges a few seconds at a time from the playhead: harmonics
//! and vocals come over the wire, drums are the mix minus them (exact), and
//! all three are converted to the deck's rate into the bank the deck plays,
//! the original elsewhere.  A jump to somewhere not split yet moves the
//! window.

use crate::separate::Job;
use crate::stems::{self, StemBank, SpanSource, PAGED_MARGIN, PAGED_STEP_SECS, SPLIT_SCALE};
use anyhow::{bail, ensure, Context, Result};
use serde_json::Value;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream, ToSocketAddrs};
use std::sync::atomic::Ordering;
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant};

const RATE: u32 = 44_100;

/// How long a server may take to start splitting (upload, model load)
/// before the deck gives up on it.
const START_WAIT: Duration = Duration::from_secs(60);

// ── finding a server ─────────────────────────────────────────────────────────

/// The server found over mDNS, and when the browse began.
struct Found { addr: Mutex<Option<SocketAddr>>, cv: Condvar, since: Instant,
               /// Its mDNS instance (to notice it leave) and host name.
               name: Mutex<(String, String)> }

static FOUND: OnceLock<Found> = OnceLock::new();

/// How long a split waits, from the browse's start, for one to be found
/// before it goes on without a server.  mDNS resolves stemd on a LAN in
/// about a second.
const FIND_WAIT: Duration = Duration::from_secs(4);

/// Tests point the deck at an in-process server here (the environment is
/// shared by every test in the process).
#[cfg(test)]
pub(crate) static TEST_SERVER: Mutex<Option<SocketAddr>> = Mutex::new(None);
/// Held by the deck tests that start stems jobs, so one test's server
/// isn't asked by another test's deck.
#[cfg(test)]
pub(crate) static TEST_DECKS: Mutex<()> = Mutex::new(());

/// At startup: look for a stemd server over mDNS from now on, so one is
/// known by the time a track's STEMS open (not with `OPENDECK_STEMD_SERVER`),
/// and check the server's health every [`CHECK_EVERY`] for MENU → STEM
/// SERVER.  Nothing with `OPENDECK_STEMD_CLIENT=0`.
pub fn discover() {
    if cfg!(test) || client_off() { return; }
    if std::env::var("OPENDECK_STEMD_SERVER").is_err() { found(); }
    status_mut(|s| s.state = ServerState::Searching);
    std::thread::Builder::new().name("stemd-health".into()).spawn(monitor).ok();
}

fn client_off() -> bool { std::env::var("OPENDECK_STEMD_CLIENT").is_ok_and(|v| v == "0") }

/// `OPENDECK_STEMD_SERVER` as an address (port 8420 when it names none).
fn env_server() -> Option<Option<SocketAddr>> {
    let s = std::env::var("OPENDECK_STEMD_SERVER").ok()?;
    let s = if s.contains(':') { s } else { format!("{s}:{}", opendeck_stemd::PORT) };
    Some(s.to_socket_addrs().ok().and_then(|mut a| a.next()))
}

fn found() -> &'static Found {
    FOUND.get_or_init(|| {
        std::thread::Builder::new().name("stemd-browse".into()).spawn(browse).ok();
        Found { addr: Mutex::new(None), cv: Condvar::new(), since: Instant::now(), name: Mutex::new(Default::default()) }
    })
}

/// The stemd server to use, if any: `OPENDECK_STEMD_SERVER`, else one found
/// over mDNS.  Blocks (the stems job's thread) until the browse has had
/// [`FIND_WAIT`]: a split asked for just after startup, or on a deck whose
/// browse only starts now, would otherwise give up a moment before the
/// server is found, and a track's split is tried once.
pub fn server() -> Option<SocketAddr> {
    #[cfg(test)]
    { return *TEST_SERVER.lock().unwrap(); }
    #[allow(unreachable_code)]
    if client_off() { return None; }
    if let Some(a) = env_server() { return a; }
    let f = found();
    let a = wait_found(f, FIND_WAIT);
    if a.is_none() { log::info!("stemd: no server found over mDNS"); }
    a
}

/// The server in `f`, waiting until `wait` after the browse began for one.
fn wait_found(f: &Found, wait: Duration) -> Option<SocketAddr> {
    let g = f.addr.lock().unwrap_or_else(|e| e.into_inner());
    let left = wait.saturating_sub(f.since.elapsed());
    *f.cv.wait_timeout_while(g, left, |a| a.is_none()).unwrap_or_else(|e| e.into_inner()).0
}

/// Browse `_stemd._tcp`: keep the latest server that isn't this device,
/// and forget it when it leaves (its goodbye, or its record running out).
fn browse() {
    use opendeck_stemd::mdns_sd::ServiceEvent;
    let Ok(d) = opendeck_stemd::mdns_sd::ServiceDaemon::new() else { return };
    let Ok(rx) = d.browse("_stemd._tcp.local.") else { return };
    let own: Vec<std::net::IpAddr> = if_addrs::get_if_addrs().map(|v| v.into_iter().map(|i| i.ip()).collect()).unwrap_or_default();
    while let Ok(ev) = rx.recv() {
        let Some(f) = FOUND.get() else { continue };
        match ev {
            ServiceEvent::ServiceResolved(info) => {
                let port = info.get_port();
                if let Some(ip) = info.get_addresses().iter().map(|a| a.to_ip_addr()).find(|ip| ip.is_ipv4() && !own.contains(ip)) {
                    log::info!("stemd: found a server at {ip}:{port} ({})", info.get_fullname());
                    let host = info.get_hostname().trim_end_matches('.').trim_end_matches(".local").to_string();
                    *f.name.lock().unwrap_or_else(|e| e.into_inner()) = (info.get_fullname().to_string(), host);
                    *f.addr.lock().unwrap_or_else(|e| e.into_inner()) = Some(SocketAddr::new(ip, port));
                    f.cv.notify_all();
                    refresh();
                }
            }
            ServiceEvent::ServiceRemoved(_, fullname) => {
                let mut name = f.name.lock().unwrap_or_else(|e| e.into_inner());
                if name.0 == fullname {
                    log::info!("stemd: {fullname} left");
                    *name = Default::default();
                    *f.addr.lock().unwrap_or_else(|e| e.into_inner()) = None;
                    refresh();
                }
            }
            _ => {}
        }
    }
}

// ── status (MENU → STEM SERVER) ──────────────────────────────────────────────

/// How often the server's health is checked (and at once when MENU or the
/// STEM SERVER page opens, or the browse finds or loses a server).
const CHECK_EVERY: Duration = Duration::from_secs(10);

/// The stem server as MENU → STEM SERVER shows it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Status {
    pub state: ServerState,
    pub via: Via,
    pub addr: Option<SocketAddr>,
    /// Its host name over mDNS ("Bens-MacBook-Pro"), else empty.
    pub host: String,
    /// From its health: `stemd 0.3.0`, the protocol (1 or 2), the model
    /// (`htdemucs_ft`), what it runs on (`MLX on GPU · Balanced`), and
    /// whether it gives bass and other apart (four stems).
    pub version: String,
    pub protocol: u8,
    pub model: String,
    pub engine: String,
    pub four: bool,
    /// Why it is unreachable or can't split.
    pub error: String,
    pub checked: Option<Instant>,
    /// The last split asked of a server since startup.
    pub last: Option<LastSplit>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ServerState {
    /// `OPENDECK_STEMD_CLIENT=0`.
    #[default]
    Off,
    /// Browsing mDNS, nothing found yet.
    Searching,
    /// Browsing for longer than a split waits, still nothing.
    NotFound,
    Ready,
    /// Found or named, but its health doesn't answer.
    Unreachable,
    /// Answers, but can't split for this deck (rate, parts, no sessions).
    CantSplit,
}

/// How the server was chosen.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Via { #[default] None, Mdns, Env }

#[derive(Clone, Debug, PartialEq)]
pub struct LastSplit {
    /// Stems asked for (3 or 4) and given.
    pub asked: usize,
    pub stems: usize,
    pub started: Instant,
    /// 0–1 of the track's steps filled.
    pub done: f32,
    /// When the stems at the playhead, and the whole track, were in.
    pub first_s: Option<f32>,
    pub whole_s: Option<f32>,
    pub outcome: Outcome,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Outcome { Running, Complete, Cancelled, Failed(String) }

static STATUS: Mutex<Option<Status>> = Mutex::new(None);
static POKE: (Mutex<bool>, Condvar) = (Mutex::new(false), Condvar::new());

/// The stem server's status now.
pub fn status() -> Status { STATUS.lock().unwrap_or_else(|e| e.into_inner()).clone().unwrap_or_default() }

fn status_mut(f: impl FnOnce(&mut Status)) {
    f(STATUS.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(Status::default));
}

fn last_mut(f: impl FnOnce(&mut LastSplit)) { status_mut(|s| if let Some(l) = s.last.as_mut() { f(l) }); }

/// Check the server again now (MENU opened, the page opened).
pub fn refresh() {
    *POKE.0.lock().unwrap_or_else(|e| e.into_inner()) = true;
    POKE.1.notify_all();
}

/// The health thread: the current server, checked every [`CHECK_EVERY`]
/// and whenever [`refresh`] asks.
fn monitor() {
    loop {
        let (via, addr, host) = match env_server() {
            Some(a) => (Via::Env, a, String::new()),
            None => {
                let f = found();
                let a = *f.addr.lock().unwrap_or_else(|e| e.into_inner());
                (Via::Mdns, a, f.name.lock().unwrap_or_else(|e| e.into_inner()).1.clone())
            }
        };
        let mut next = match addr {
            Some(a) => check(a),
            None if via == Via::Env => Status { state: ServerState::Unreachable, error: "OPENDECK_STEMD_SERVER is not an address".into(), ..Default::default() },
            None if found().since.elapsed() < FIND_WAIT => Status { state: ServerState::Searching, ..Default::default() },
            None => Status { state: ServerState::NotFound, ..Default::default() },
        };
        next.via = via;
        next.host = host;
        next.checked = Some(Instant::now());
        status_mut(|s| { next.last = s.last.take(); *s = next; });
        let g = POKE.0.lock().unwrap_or_else(|e| e.into_inner());
        let wait = if addr.is_none() && found_recently() { Duration::from_millis(500) } else { CHECK_EVERY };
        let (mut g, _) = POKE.1.wait_timeout_while(g, wait, |poked| !*poked).unwrap_or_else(|e| e.into_inner());
        *g = false;
    }
}

/// Still inside the first [`FIND_WAIT`] of the browse (SEARCHING turns to
/// NONE FOUND when it ends).
fn found_recently() -> bool { FOUND.get().is_some_and(|f| f.since.elapsed() < FIND_WAIT) }

/// One health check of the server at `addr`.
fn check(addr: SocketAddr) -> Status {
    let mut s = Status { addr: Some(addr), ..Default::default() };
    match health(addr) {
        Err(e) => { s.state = ServerState::Unreachable; s.error = format!("{:#}", e.root_cause()); }
        Ok(None) => { s.state = ServerState::CantSplit; s.error = "no stemd health at /v2 or /v1".into(); }
        Ok(Some((proto, hj, text))) => {
            let str_of = |k: &str| hj[k].as_str().unwrap_or("").to_string();
            s.protocol = proto as u8;
            s.version = match str_of("version") { v if v.is_empty() => String::new(), v => format!("stemd {v}") };
            s.model = str_of("model");
            if s.model.is_empty() { s.model = str_of("model_id"); }
            s.engine = [str_of("backend").to_uppercase(), str_of("device").to_uppercase(), str_of("preset")]
                .into_iter().filter(|x| !x.is_empty()).collect::<Vec<_>>().join(" · ");
            let offers = |p: &str| hj["parts"].as_array().is_some_and(|a| a.iter().any(|x| x == p));
            s.four = offers("bass") && offers("other");
            match unfit(proto, &hj, &text) {
                Some(why) => { s.state = ServerState::CantSplit; s.error = why.into(); }
                None => s.state = ServerState::Ready,
            }
        }
    }
    s
}

/// Why a server whose health this is can't split for the deck, if it can't.
fn unfit(proto: Proto, hj: &Value, text: &str) -> Option<&'static str> {
    if hj["sample_rate"].as_u64() != Some(RATE as u64) || hj["channels"].as_u64() != Some(2) { return Some("not 44.1 kHz stereo"); }
    if !text.contains("\"harmonics\"") || !text.contains("\"vocals\"") { return Some("no harmonics and vocals"); }
    if proto == Proto::V2 && hj["session"].is_null() { return Some("no sessions (its model can't split segment by segment)"); }
    None
}

impl Status {
    /// Its name on the deck: the host over mDNS, else the address.
    pub fn name(&self) -> String {
        if !self.host.is_empty() { self.host.clone() } else { self.addr.map(|a| a.to_string()).unwrap_or_default() }
    }

    /// The MENU row's value.
    pub fn summary(&self) -> String {
        let n = self.name();
        match self.state {
            ServerState::Off => "OFF".into(),
            ServerState::Searching => "SEARCHING   ▶".into(),
            ServerState::NotFound => "NONE FOUND   ▶".into(),
            ServerState::Ready if self.last.as_ref().is_some_and(|l| l.outcome == Outcome::Running) =>
                format!("{n} · SPLITTING {:.0}%   ▶", self.last.as_ref().map_or(0.0, |l| l.done * 100.0)),
            ServerState::Ready => format!("{n} · READY   ▶"),
            ServerState::Unreachable => format!("{n} · UNREACHABLE   ▶"),
            ServerState::CantSplit => format!("{n} · CAN'T SPLIT   ▶"),
        }
    }

    /// The STEM SERVER page: a caption and a value a line.
    pub fn lines(&self, now: Instant) -> Vec<(&'static str, String)> {
        let mut v = Vec::new();
        v.push(("STATUS", match self.state {
            ServerState::Off => "OFF   (OPENDECK_STEMD_CLIENT=0)".into(),
            ServerState::Searching => "SEARCHING THE NETWORK".into(),
            ServerState::NotFound => "NO STEM SERVER FOUND ON THE NETWORK".into(),
            ServerState::Ready => "READY".into(),
            ServerState::Unreachable => "UNREACHABLE".into(),
            ServerState::CantSplit => "CAN'T SPLIT FOR THIS DECK".into(),
        }));
        if !self.error.is_empty() { v.push(("PROBLEM", self.error.clone())); }
        if let Some(a) = self.addr {
            v.push(("SERVER", if self.host.is_empty() { a.to_string() } else { format!("{}   {a}", self.host) }));
        }
        match self.via {
            Via::Mdns => v.push(("FOUND BY", "mDNS   (_stemd._tcp)".into())),
            Via::Env => v.push(("FOUND BY", "OPENDECK_STEMD_SERVER".into())),
            Via::None => {}
        }
        if !self.version.is_empty() || self.protocol > 0 {
            v.push(("SOFTWARE", format!("{}   protocol {}", self.version, self.protocol).trim().to_string()));
        }
        if !self.model.is_empty() {
            v.push(("MODEL", if self.engine.is_empty() { self.model.clone() } else { format!("{}   {}", self.model, self.engine) }));
        }
        if self.state == ServerState::Ready || self.state == ServerState::CantSplit {
            v.push(("STEMS", if self.four { "3 OR 4".into() } else { "3 ONLY   (4 STEMS gives 3 from it)".into() }));
        }
        if let Some(c) = self.checked {
            v.push(("CHECKED", format!("{} s ago", now.saturating_duration_since(c).as_secs())));
        }
        v.push(("LAST SPLIT", match &self.last {
            None => "none since startup".into(),
            Some(l) => {
                let stems = if l.stems != l.asked { format!("{} stems (asked {})", l.stems, l.asked) } else { format!("{} stems", l.stems) };
                let ago = now.saturating_duration_since(l.started).as_secs();
                let first = l.first_s.map(|t| format!(" · playhead in {t:.1} s")).unwrap_or_default();
                match &l.outcome {
                    Outcome::Running => format!("{stems} · splitting {:.0}%{first}", l.done * 100.0),
                    Outcome::Complete => format!("{stems}{first} · whole track in {:.1} s · {ago} s ago", l.whole_s.unwrap_or(0.0)),
                    Outcome::Cancelled => format!("{stems} · stopped (track changed) · {ago} s ago"),
                    Outcome::Failed(e) => format!("failed: {e} · {ago} s ago"),
                }
            }
        }));
        v
    }
}

// ── HTTP ─────────────────────────────────────────────────────────────────────

struct Reply { status: u16, headers: Vec<(String, String)>, body: Vec<u8> }

impl Reply {
    fn json(&self) -> Result<Value> { serde_json::from_slice(&self.body).context("server reply is not JSON") }
    fn header(&self, k: &str) -> Option<&str> { self.headers.iter().find(|(h, _)| h.eq_ignore_ascii_case(k)).map(|(_, v)| v.as_str()) }
}

fn http(addr: SocketAddr, method: &str, path: &str, body: &[u8]) -> Result<Reply> {
    http_typed(addr, method, path, "application/octet-stream", body)
}

/// A request whose body is `content_type` (stemd 0.3.0 refuses a window
/// that isn't `application/json`).
fn http_typed(addr: SocketAddr, method: &str, path: &str, content_type: &str, body: &[u8]) -> Result<Reply> {
    let mut c = TcpStream::connect_timeout(&addr, Duration::from_secs(3)).with_context(|| format!("stemd {addr}"))?;
    c.set_read_timeout(Some(Duration::from_secs(30)))?;
    write!(c, "{method} {path} HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\nContent-Length: {}\r\n", body.len())?;
    if !body.is_empty() { write!(c, "Content-Type: {content_type}\r\n")?; }
    write!(c, "\r\n")?;
    c.write_all(body)?;
    let mut out = Vec::new();
    c.read_to_end(&mut out)?;
    let e = out.windows(4).position(|w| w == b"\r\n\r\n").context("no HTTP header")?;
    let head = String::from_utf8_lossy(&out[..e]).to_string();
    let status = head.split_whitespace().nth(1).and_then(|s| s.parse().ok()).context("no status")?;
    let headers = head.lines().skip(1).filter_map(|l| l.split_once(':').map(|(k, v)| (k.trim().to_string(), v.trim().to_string()))).collect();
    Ok(Reply { status, headers, body: out[e + 4..].to_vec() })
}

// ── a session ────────────────────────────────────────────────────────────────

/// Source frames of one role as fetched for a step, for `deck_span`
/// (zeros outside what was fetched, which `deck_span` never asks for).
struct Fetched { from: usize, data: Vec<i16>, frames: usize }

impl SpanSource for Fetched {
    fn frames(&self) -> usize { self.frames }
    fn source(&mut self, _: &mut dyn opendeck_stems::Media, a: usize, b: usize) -> Result<Vec<i16>> {
        let b = b.min(self.frames);
        Ok((a..b).flat_map(|f| {
            let i = f.checked_sub(self.from).map(|k| k * 2).filter(|k| k + 1 < self.data.len());
            match i { Some(k) => [self.data[k], self.data[k + 1]], None => [0, 0] }
        }).collect())
    }
}

/// Stems for `track` (interleaved stereo at `deck_sr`) from the server at
/// `addr`.  The bank goes on `job` as soon as it has stems in it; returns
/// once it is complete.  `Ok(None)`: the server can't (incompatible, no
/// sessions, never started).  `stems`: 3 (drums, vocal, harmonics) or 4
/// (drums, bass, instruments, vocal; MENU → STEM SPLIT); three when the
/// server can't give bass and other apart.
pub fn load(addr: SocketAddr, track: &Arc<Vec<f32>>, deck_sr: u32, stems: usize, job: &Job) -> Result<Option<Arc<StemBank>>> {
    status_mut(|s| s.last = Some(LastSplit { asked: stems, stems, started: Instant::now(), done: 0.0, first_s: None, whole_s: None, outcome: Outcome::Running }));
    let r = load_from(addr, track, deck_sr, stems, job);
    last_mut(|l| l.outcome = match &r {
        // A bank the server stopped filling partway keeps its reason.
        Ok(Some(_)) => match &l.outcome { Outcome::Failed(_) => l.outcome.clone(), _ => Outcome::Complete },
        _ if job.cancel.load(Ordering::Relaxed) => Outcome::Cancelled,
        Ok(None) => match &l.outcome { Outcome::Failed(_) => l.outcome.clone(), _ => Outcome::Failed("no stems".into()) },
        Err(e) => Outcome::Failed(format!("{:#}", e.root_cause())),
    });
    r
}

/// The server can't: log it, note it for MENU → STEM SERVER, no stems.
fn refuse(addr: SocketAddr, why: String) -> Result<Option<Arc<StemBank>>> {
    log::info!("stemd: {addr}: {why}");
    last_mut(|l| l.outcome = Outcome::Failed(why));
    Ok(None)
}

fn load_from(addr: SocketAddr, track: &Arc<Vec<f32>>, deck_sr: u32, stems: usize, job: &Job) -> Result<Option<Arc<StemBank>>> {
    let t0 = Instant::now();
    let Some((proto, hj, text)) = health(addr)? else { return refuse(addr, "no stemd health".into()) };
    if let Some(why) = unfit(proto, &hj, &text) { return refuse(addr, why.into()); }
    let offers = |p: &str| hj["parts"].as_array().is_some_and(|a| a.iter().any(|x| x == p));
    let wire: &[&str] = if stems == 4 && offers("bass") && offers("other") { &FOUR_WIRE } else {
        if stems == 4 { log::info!("stemd: {addr} has no bass and other apart: three stems"); }
        &THREE_WIRE
    };
    last_mut(|l| l.stems = wire.len() + 1);
    let cancelled = || job.cancel.load(Ordering::Relaxed);
    let mix = Arc::new(crate::audio::resample_interleaved(track, 2, deck_sr, RATE)?);
    let frames = mix.len() / 2;
    ensure!(frames > 0, "empty track");
    let base = proto.sessions();
    // Three stems: the server's default parts (harmonics, vocals), which
    // every stemd and OpenDeck serves.  Four: asked for by name.
    let parts = if wire.len() == 3 { format!("&parts={}", wire.join(",")) } else { String::new() };
    let open = http(addr, "POST", &format!("{base}?frames={frames}&sample_rate={RATE}&channels=2&format=f32le&output_format=pcm32{parts}"), b"")?;
    if open.status != 201 && open.status != 200 {
        return refuse(addr, format!("no sessions ({}): {}", open.status, String::from_utf8_lossy(&open.body)));
    }
    let id = open.json()?["id"].as_str().context("no session id")?.to_string();
    log::info!("stemd: {addr} session {id} open (protocol {}, {} stems)", proto as u8, wire.len() + 1);
    let res = run_session(addr, proto, &id, wire, &mix, track, deck_sr, job, t0);
    let _ = http(addr, "DELETE", &format!("{base}/{id}"), b"");
    if cancelled() { bail!("cancelled"); }
    res
}

/// The parts fetched, in the bank's order after drums (which the deck
/// rebuilds as the mix minus them, so the stems sum to the track exactly):
/// three stems are drums, vocal, harmonics (bass + other); four are drums,
/// bass, other (INSTRUMENTS), vocal, as a split on the device gives them.
const THREE_WIRE: [&str; 2] = ["vocals", "harmonics"];
const FOUR_WIRE: [&str; 3] = ["bass", "other", "vocals"];

/// stemd's protocol: 1 (`/v1`, stemd 0.2.0 and earlier, and OpenDeck's own
/// server) or 2 (`/v2`, stemd 0.3.0 on, where `/v1` keeps only health and
/// whole-track jobs, and `/v1/sessions` answers `410`).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Proto { V1 = 1, V2 = 2 }

impl Proto {
    fn sessions(self) -> &'static str { match self { Proto::V1 => "/v1/sessions", Proto::V2 => "/v2/sessions" } }

    /// The window: split around `needle` first (30 s ahead, 2 s behind),
    /// then the rest of the track.  Protocol 1 has one needle with an
    /// `ahead` and a `behind`; protocol 2 a list of regions, each with its
    /// own priority (0–49 before whole-track jobs, 50–99 only when none
    /// wait) that ask for nothing outside them, so the rest of the track
    /// is asked for too: after the needle, then before it.
    fn window(self, needle: usize, frames: usize) -> serde_json::Value {
        match self {
            Proto::V1 => serde_json::json!({ "needle": needle, "ahead": { "frames": RATE * 30, "priority": "critical" }, "behind": { "frames": RATE * 2, "priority": "bonus" } }),
            Proto::V2 => serde_json::json!({ "regions": [
                { "at": needle, "ahead": RATE * 30, "behind": RATE * 2, "priority": 0 },
                { "at": needle, "ahead": frames - needle, "priority": 10 },
                { "at": needle, "behind": needle, "priority": 20 },
            ] }),
        }
    }
}

/// The server's health and the protocol it speaks: `/v2/health` first,
/// else `/v1/health`.  `None`: neither answers.
fn health(addr: SocketAddr) -> Result<Option<(Proto, Value, String)>> {
    for (proto, path) in [(Proto::V2, "/v2/health"), (Proto::V1, "/v1/health")] {
        let h = http(addr, "GET", path, b"")?;
        if h.status == 200 {
            return Ok(Some((proto, h.json()?, String::from_utf8_lossy(&h.body).into_owned())));
        }
    }
    Ok(None)
}

fn spans(v: &Value) -> Vec<(usize, usize)> {
    v.as_array().map(|a| a.iter().filter_map(|r| Some((r[0].as_u64()? as usize, r[1].as_u64()? as usize))).collect()).unwrap_or_default()
}

/// Where in the track (source frames, half-open) every stem in `wire`
/// can be read: `ready` (split in memory), and in protocol 2 what
/// the server has stored for the track.  A track stemd split before (the
/// same track loaded again) is stored and never `ready`: its session is
/// `complete` with `ready: []` and each stem `stored: whole`, or in
/// `pieces` (spans of piece indexes; piece k is `k × stride_frames` on).
fn available(v: &Value, frames: usize, wire: &[&str]) -> Vec<(usize, usize)> {
    let mut out = spans(&v["ready"]);
    let stride = v["grid"]["stride_frames"].as_u64().unwrap_or(0) as usize;
    let stored = |name: &str| -> Vec<(usize, usize)> {
        let Some(st) = v["stems"].as_array().and_then(|a| a.iter().find(|s| s["name"] == name)) else { return Vec::new() };
        match st["stored"].as_str() {
            Some("whole") => vec![(0, frames)],
            Some("pieces") if stride > 0 => spans(&st["pieces"]).into_iter()
                .map(|(a, b)| ((a * stride).min(frames), (b * stride).min(frames))).filter(|(a, b)| a < b).collect(),
            _ => Vec::new(),
        }
    };
    let both = |xs: &[(usize, usize)], ys: &[(usize, usize)]| -> Vec<(usize, usize)> {
        xs.iter().flat_map(|&(a0, a1)| ys.iter().filter_map(move |&(b0, b1)| {
            let (x, y) = (a0.max(b0), a1.min(b1));
            (x < y).then_some((x, y))
        })).collect()
    };
    let mut all = stored(wire[0]);
    for name in &wire[1..] { all = both(&all, &stored(name)); }
    out.extend(all);
    out
}

#[allow(clippy::too_many_arguments)]
fn run_session(addr: SocketAddr, proto: Proto, id: &str, wire: &[&str], mix: &Arc<Vec<f32>>, track: &Arc<Vec<f32>>, deck_sr: u32, job: &Job, t0: Instant) -> Result<Option<Arc<StemBank>>> {
    let frames = mix.len() / 2;
    let cancelled = || job.cancel.load(Ordering::Relaxed);
    let deck_frames = track.len() / 2;
    let src_of = |deck_frame: usize| (deck_frame as u64 * RATE as u64 / deck_sr as u64) as usize;
    let playhead = || job.playhead.as_ref().map_or(0, |p| p.load(Ordering::Relaxed) as usize / 2);
    let base = format!("{}/{id}", proto.sessions());
    let window = |needle: usize| -> Result<()> {
        let body = proto.window(needle.min(frames - 1), frames);
        let r = http_typed(addr, "PUT", &format!("{base}/window"), "application/json", body.to_string().as_bytes())?;
        ensure!((200..300).contains(&r.status), "window: {} {}", r.status, String::from_utf8_lossy(&r.body));
        Ok(())
    };
    // The needle the server splits from: the start of the deck step the
    // playhead is in, less the margin a step reads before itself, so the
    // first stretch split covers the step whole.
    let step = stems::step_frames(deck_sr);
    let needle_for = |deck_frame: usize| src_of(deck_frame / step * step).saturating_sub(PAGED_MARGIN + 2048);
    let mut told = needle_for(playhead());
    window(told)?;
    // Upload, the stretch at the playhead first (10 s pieces).
    let piece = RATE as usize * 10;
    let n = frames.div_ceil(piece);
    let first = (told / piece).min(n - 1);
    for k in (first..n).chain(0..first) {
        if cancelled() { bail!("cancelled"); }
        let (a, b) = (k * piece, ((k + 1) * piece).min(frames));
        let body: Vec<u8> = mix[a * 2..b * 2].iter().flat_map(|v| v.to_le_bytes()).collect();
        let r = http(addr, "PUT", &format!("{base}/pcm?offset={a}"), &body)?;
        ensure!((200..300).contains(&r.status), "upload {a}: {} {}", r.status, String::from_utf8_lossy(&r.body));
    }
    log::info!("stemd: {addr} session {id}: {frames} frames up in {:.2}s", t0.elapsed().as_secs_f32());

    let mut bank = StemBank::filling_split_n(track, wire.len() + 1);
    bank.prepared = true;
    let bank = Arc::new(bank);
    let steps = deck_frames.div_ceil(step).max(1);
    let mut done = vec![false; steps];
    let (mut n_done, mut first_at) = (0usize, None);
    // Source frames a deck step needs (deck_span's margin and rounding).
    let span = |k: usize| {
        let (a, b) = (k * step, ((k + 1) * step).min(deck_frames));
        let s0 = src_of(a).saturating_sub(PAGED_MARGIN + 1024);
        let s1 = (src_of(b) + PAGED_MARGIN + 2).min(frames);
        (a, b, s0, s1)
    };
    let mut ready: Vec<(usize, usize)> = Vec::new();
    let mut dummy = opendeck_stems::DirMedia::new("/nonexistent");
    let started = Instant::now();
    while n_done < steps {
        if cancelled() { bail!("cancelled"); }
        let at = (playhead() / step).min(steps - 1);
        let covered = |s0: usize, s1: usize| ready.iter().any(|(x, y)| *x <= s0 && s1 <= *y);
        let next = (at..steps).chain(0..at).find(|&k| !done[k] && { let (_, _, s0, s1) = span(k); covered(s0, s1) });
        let Some(k) = next else {
            // Waiting: the deck jumped somewhere not split yet → move the window.
            let now = needle_for(playhead());
            if !done[at] && now != told { told = now; window(told)?; }
            let v = http(addr, "GET", &base, b"")?;
            if v.status != 200 { bail!("session gone ({})", v.status); }
            let vj = v.json()?;
            ready = available(&vj, frames, wire);
            match vj["state"].as_str() {
                // Protocol 1 says `failed`; protocol 2 `closed`, with an `error`.
                Some("failed" | "closed") => {
                    log::warn!("stemd: {addr} session {id} {} ({}); {n_done} of {steps} steps have stems", vj["state"], vj["error"]);
                    let why = vj["error"].as_str().map(str::to_string).unwrap_or_else(|| vj["error"].to_string());
                    last_mut(|l| l.outcome = Outcome::Failed(format!("the server ended the split: {why}")));
                    return Ok((n_done > 0).then_some(bank));
                }
                Some("ended") if ready.is_empty() => return refuse(addr, format!("session {id} ended with no stems")),
                _ => {}
            }
            if n_done == 0 && ready.is_empty() && started.elapsed() > START_WAIT {
                return refuse(addr, format!("never started splitting ({} s)", START_WAIT.as_secs()));
            }
            std::thread::sleep(Duration::from_millis(100));
            continue;
        };
        let (a, b, s0, s1) = span(k);
        let get = |name: &str| -> Result<Vec<f32>> {
            let r = http(addr, "GET", &format!("{base}/stems/{name}?from={s0}&to={s1}"), b"")?;
            ensure!(r.status == 200, "{name} {s0}..{s1}: {}", r.status);
            let gain: f32 = r.header("x-stemd-gain").and_then(|g| g.parse().ok()).unwrap_or(1.0);
            Ok(r.body.chunks_exact(4).map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]]) / gain).collect())
        };
        let parts = wire.iter().map(|n| get(n)).collect::<Result<Vec<_>>>()?;
        ensure!(parts.iter().all(|p| p.len() == (s1 - s0) * 2), "short range");
        // Drums = the mix minus the others: the stems sum exactly.
        let d: Vec<f32> = (0..(s1 - s0) * 2).map(|i| mix[s0 * 2 + i] - parts.iter().map(|p| p[i]).sum::<f32>()).collect();
        let q = |x: &[f32]| -> Fetched { Fetched { from: s0, frames, data: x.iter().map(|v| (v / SPLIT_SCALE * 32768.0).round().clamp(-32768.0, 32767.0) as i16).collect() } };
        let got = std::iter::once(&d).chain(&parts)
            .map(|x| stems::deck_span(&mut q(x), &mut dummy, RATE, deck_sr, a as isize, b as isize))
            .collect::<Result<Vec<_>>>()?;
        bank.write(a * 2, &got);
        if n_done == 0 { let _ = job.bank.set(Arc::clone(&bank)); }
        done[k] = true;
        n_done += 1;
        job.progress.store((n_done * 1000 / steps) as u32, Ordering::Relaxed);
        let first = *first_at.get_or_insert(t0.elapsed());
        last_mut(|l| { l.done = n_done as f32 / steps as f32; l.first_s.get_or_insert(first.as_secs_f32()); });
    }
    bank.finish(deck_sr);
    last_mut(|l| l.whole_s = Some(t0.elapsed().as_secs_f32()));
    log::info!("stemd: {addr} session {id} complete; first {PAGED_STEP_SECS}s playable in {:.2}s, whole in {:.1}s",
               first_at.unwrap_or_default().as_secs_f32(), t0.elapsed().as_secs_f32());
    Ok(Some(bank))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, AtomicU64};

    /// A track stemd already has (loaded again): its session is complete
    /// with nothing `ready`, the stems stored whole or in pieces, and those
    /// count as readable (on stemd 0.3.0 the deck waited 60 s for `ready`,
    /// then gave up).
    #[test]
    fn stored_stems_count_as_ready() {
        let frames = 1_323_000;
        let whole = serde_json::json!({ "ready": [], "complete": true, "grid": { "stride_frames": 257_985 },
            "stems": [{ "name": "harmonics", "stored": "whole" }, { "name": "vocals", "stored": "whole" }] });
        assert_eq!(available(&whole, frames, &THREE_WIRE), vec![(0, frames)]);
        let pieces = serde_json::json!({ "ready": [[0, 1000]], "grid": { "stride_frames": 100_000 },
            "stems": [{ "name": "harmonics", "stored": "pieces", "pieces": [[0, 4], [7, 14]] },
                      { "name": "vocals", "stored": "pieces", "pieces": [[2, 9]] }] });
        assert_eq!(available(&pieces, frames, &THREE_WIRE), vec![(0, 1000), (200_000, 400_000), (700_000, 900_000)]);
        let one = serde_json::json!({ "ready": [], "grid": { "stride_frames": 100_000 },
            "stems": [{ "name": "harmonics", "stored": "whole" }, { "name": "vocals", "stored": "none" }] });
        assert!(available(&one, frames, &THREE_WIRE).is_empty(), "only stretches both stems have");
        // Four stems: what bass, other and vocals all have.
        let four = serde_json::json!({ "ready": [], "grid": { "stride_frames": 100_000 },
            "stems": [{ "name": "bass", "stored": "whole" }, { "name": "other", "stored": "pieces", "pieces": [[0, 5]] },
                      { "name": "vocals", "stored": "pieces", "pieces": [[3, 9]] }] });
        assert_eq!(available(&four, frames, &FOUR_WIRE), vec![(300_000, 500_000)]);
        // Protocol 1 (OpenDeck's own server): `ready` only.
        assert_eq!(available(&serde_json::json!({ "ready": [[5, 9]] }), frames, &THREE_WIRE), vec![(5, 9)]);
    }

    /// MENU → STEM SERVER's health check: OpenDeck's own server answers
    /// (protocol 1, three stems only); a port nothing listens on is
    /// unreachable, with the reason.
    #[test]
    fn the_health_check_says_what_the_server_is() {
        let resample: opendeck_stemd::Resample = Arc::new(|x, f, t| crate::audio::resample_interleaved(x, 2, f, t).unwrap());
        let srv = opendeck_stemd::start(opendeck_stemd::Config { port: 0, advertise: false, resample, version: "9.9.9".into() },
                                        Arc::new(crate::stemdsrv::ModelSplitter::new())).unwrap();
        let s = check(format!("127.0.0.1:{}", srv.port).parse().unwrap());
        assert_eq!((s.state, s.protocol, s.four), (ServerState::Ready, 1, false), "{s:?}");
        let gone = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap();   // bound, then dropped
        let s = check(gone);
        assert_eq!(s.state, ServerState::Unreachable);
        assert!(!s.error.is_empty() && s.summary().contains("UNREACHABLE"), "{s:?}");
    }

    /// What the MENU row and the STEM SERVER page say.
    #[test]
    fn the_status_reads_as_the_deck_shows_it() {
        let now = Instant::now();
        let mut s = Status { state: ServerState::Ready, via: Via::Mdns, addr: Some("192.168.178.108:8420".parse().unwrap()),
                             host: "Bens-MacBook-Pro".into(), version: "stemd 0.3.0".into(), protocol: 2, model: "htdemucs_ft".into(),
                             engine: "MLX · GPU · Balanced".into(), four: true, checked: Some(now), ..Default::default() };
        assert_eq!(s.summary(), "Bens-MacBook-Pro · READY   ▶");
        let page = s.lines(now);
        let line = |cap: &str| page.iter().find(|(c, _)| *c == cap).map(|(_, v)| v.clone());
        assert_eq!(line("STATUS").as_deref(), Some("READY"));
        assert_eq!(line("SERVER").as_deref(), Some("Bens-MacBook-Pro   192.168.178.108:8420"));
        assert_eq!(line("FOUND BY").as_deref(), Some("mDNS   (_stemd._tcp)"));
        assert_eq!(line("SOFTWARE").as_deref(), Some("stemd 0.3.0   protocol 2"));
        assert_eq!(line("MODEL").as_deref(), Some("htdemucs_ft   MLX · GPU · Balanced"));
        assert_eq!(line("STEMS").as_deref(), Some("3 OR 4"));
        assert_eq!(line("LAST SPLIT").as_deref(), Some("none since startup"));
        assert!(line("PROBLEM").is_none());

        s.last = Some(LastSplit { asked: 4, stems: 4, started: now, done: 0.4, first_s: Some(2.7), whole_s: None, outcome: Outcome::Running });
        assert_eq!(s.summary(), "Bens-MacBook-Pro · SPLITTING 40%   ▶");
        assert_eq!(s.lines(now).last().unwrap().1, "4 stems · splitting 40% · playhead in 2.7 s");
        s.last = Some(LastSplit { asked: 4, stems: 3, started: now, done: 1.0, first_s: Some(2.7), whole_s: Some(5.3), outcome: Outcome::Complete });
        assert_eq!(s.lines(now).last().unwrap().1, "3 stems (asked 4) · playhead in 2.7 s · whole track in 5.3 s · 0 s ago");

        let s = Status { state: ServerState::Unreachable, via: Via::Env, addr: Some("10.0.0.9:8420".parse().unwrap()),
                         error: "Connection refused (os error 61)".into(), ..Default::default() };
        assert_eq!(s.summary(), "10.0.0.9:8420 · UNREACHABLE   ▶");
        let page = s.lines(now);
        assert!(page.contains(&("PROBLEM", "Connection refused (os error 61)".into())));
        assert!(page.contains(&("FOUND BY", "OPENDECK_STEMD_SERVER".into())));
        assert_eq!(Status { state: ServerState::NotFound, ..Default::default() }.summary(), "NONE FOUND   ▶");
        assert_eq!(Status::default().summary(), "OFF");
    }

    /// A split asked for while the browse is still looking waits for the
    /// server it finds (on the deck it took about 1 s, and the split, tried
    /// once per track, had already gone on without one); with none found
    /// it goes on once the wait is up.
    #[test]
    fn a_split_waits_for_the_browse_to_find_a_server() {
        let f = Arc::new(Found { addr: Mutex::new(None), cv: Condvar::new(), since: Instant::now(), name: Mutex::new(Default::default()) });
        let g = Arc::clone(&f);
        let addr: SocketAddr = "192.168.178.108:8420".parse().unwrap();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(300));
            *g.addr.lock().unwrap() = Some(addr);
            g.cv.notify_all();
        });
        let t = Instant::now();
        assert_eq!(wait_found(&f, Duration::from_secs(4)), Some(addr));
        assert!(t.elapsed() < Duration::from_secs(2), "returned as soon as it was found");
        assert_eq!(wait_found(&f, Duration::from_secs(4)), Some(addr), "found: no wait");

        let none = Found { addr: Mutex::new(None), cv: Condvar::new(), since: Instant::now(), name: Mutex::new(Default::default()) };
        let t = Instant::now();
        assert_eq!(wait_found(&none, Duration::from_millis(300)), None);
        assert!(t.elapsed() >= Duration::from_millis(290));
        // The wait counts from the browse's start, not from each ask.
        let t = Instant::now();
        assert_eq!(wait_found(&none, Duration::from_millis(300)), None);
        assert!(t.elapsed() < Duration::from_millis(100));
    }

    /// A jump while the session runs: the deck's playhead moves to a part
    /// not split yet, the client moves the window there, and the server's
    /// split follows (the stand-in records where the playhead it was given
    /// went).
    #[test]
    fn a_jump_moves_the_servers_window() {
        static LOCAL: AtomicBool = AtomicBool::new(false);
        static SEEN: std::sync::Mutex<Vec<usize>> = std::sync::Mutex::new(Vec::new());
        let slow: crate::livestems::SplitFn = Arc::new(|t, job, bank| {
            let ps = stems::PAGE;
            let n = t.len().div_ceil(ps);
            let mut done = vec![false; n];
            while let Some(p) = {
                let at = (job.playhead.as_ref().unwrap().load(Ordering::Relaxed) as usize / ps).min(n - 1);
                SEEN.lock().unwrap().push(at * ps / 2);
                (at..n).chain(0..at).find(|&p| !done[p])
            } {
                if job.cancel.load(Ordering::Relaxed) { anyhow::bail!("cancelled"); }
                let (a, b) = (p * ps, ((p + 1) * ps).min(t.len()));
                let q: Vec<i16> = t[a..b].iter().map(|v| (v * 0.25 / SPLIT_SCALE * 32768.0).round() as i16).collect();
                bank.write(a, [&q, &q, &q]);
                done[p] = true;
                std::thread::sleep(Duration::from_millis(3));
            }
            Ok(())
        });
        let resample: opendeck_stemd::Resample = Arc::new(|x, f, t| crate::audio::resample_interleaved(x, 2, f, t).unwrap());
        let srv = opendeck_stemd::start(opendeck_stemd::Config { port: 0, advertise: false, resample, version: "test".into() },
                                        Arc::new(crate::stemdsrv::ModelSplitter::with(slow, &LOCAL))).unwrap();
        let addr: SocketAddr = format!("127.0.0.1:{}", srv.port).parse().unwrap();
        let track: Arc<Vec<f32>> = Arc::new((0..RATE as usize * 60).flat_map(|i| { let v = ((i as f32) * 0.003).sin() * 0.4; [v, v] }).collect());
        let head = Arc::new(AtomicU64::new(RATE as u64 * 5 * 2));
        let job = Arc::new(Job { playhead: Some(Arc::clone(&head)), ..Default::default() });
        let (j, t) = (Arc::clone(&job), Arc::clone(&track));
        let h = std::thread::spawn(move || load(addr, &t, RATE, 3, &j));
        let t0 = Instant::now();
        while !job.bank.get().is_some_and(|b| b.range_ready(RATE as usize * 5 * 2..RATE as usize * 6 * 2)) {
            assert!(t0.elapsed() < Duration::from_secs(20));
            std::thread::sleep(Duration::from_millis(5));
        }
        head.store(RATE as u64 * 45 * 2, Ordering::Relaxed);   // the DJ jumps to 45 s
        while !job.bank.get().unwrap().range_ready(RATE as usize * 45 * 2..RATE as usize * 46 * 2) {
            assert!(t0.elapsed() < Duration::from_secs(20) && !h.is_finished(), "stems at the jump");
            std::thread::sleep(Duration::from_millis(5));
        }
        let bank = job.bank.get().unwrap().clone();
        assert!(!bank.complete(), "the jump was served before the rest of the track");
        assert!(SEEN.lock().unwrap().iter().any(|f| (RATE as usize * 40..RATE as usize * 46).contains(f)), "the server's split moved to the jump");
        job.cancel.store(true, Ordering::Relaxed);
        let _ = h.join();
    }

    /// The real model behind another OpenDeck's stemd server
    /// (`OPENDECK_SEPARATE_MODEL`), a real track (`OPENDECK_TEST_STEMD_SESSION_REAL=<file>`),
    /// a 48 kHz deck playing from 60 s in: prints when the stems at the
    /// playhead and the whole bank arrive.  Skipped without the variable.
    #[test]
    fn real_model_stemd_session() {
        let Ok(file) = std::env::var("OPENDECK_TEST_STEMD_SESSION_REAL") else { return };
        let resample: opendeck_stemd::Resample = Arc::new(|x, f, t| crate::audio::resample_interleaved(x, 2, f, t).unwrap());
        let srv = opendeck_stemd::start(opendeck_stemd::Config { port: 0, advertise: false, resample, version: "test".into() }, Arc::new(crate::stemdsrv::ModelSplitter::new())).unwrap();
        let addr: SocketAddr = format!("127.0.0.1:{}", srv.port).parse().unwrap();
        let (s, sr, _, _) = crate::audio::decode_file(std::path::Path::new(&file)).unwrap();
        let track = Arc::new(crate::audio::resample_interleaved(&s, 2, sr, 48_000).unwrap());
        let head = Arc::new(AtomicU64::new(48_000 * 60 * 2));
        let job = Arc::new(Job { playhead: Some(Arc::clone(&head)), ..Default::default() });
        let (j, t) = (Arc::clone(&job), Arc::clone(&track));
        let t0 = Instant::now();
        let h = std::thread::spawn(move || load(addr, &t, 48_000, 3, &j));
        let at = 48_000 * 60 * 2;
        while !job.bank.get().is_some_and(|b| b.range_ready(at..at + 48_000 * 2 * 4)) {
            assert!(!h.is_finished(), "no stems");
            std::thread::sleep(Duration::from_millis(20));
        }
        eprintln!("stemd session: stems at the playhead (60 s) after {:.2}s", t0.elapsed().as_secs_f32());
        let bank = h.join().unwrap().unwrap().expect("stems");
        eprintln!("stemd session: whole {:.0}s track after {:.1}s", track.len() as f32 / 96_000.0, t0.elapsed().as_secs_f32());
        assert!(bank.complete());
    }

    /// A real stemd server (`OPENDECK_TEST_STEMD_SERVER=host:port`, e.g.
    /// stemd 0.3.0, protocol 2), a 48 kHz deck playing 40 s of a tone over
    /// noise (new each run) from 20 s in, four stems then three: the stems
    /// at the playhead arrive before the whole track, the whole bank
    /// arrives with the stems asked for, and they sum to the mix.  The
    /// second load is of a track the server has stored.  Skipped without
    /// the variable.
    #[test]
    fn real_stemd_server_session() {
        let Ok(server) = std::env::var("OPENDECK_TEST_STEMD_SERVER") else { return };
        let addr: SocketAddr = server.to_socket_addrs().unwrap().next().unwrap();
        let st = check(addr);
        eprintln!("stemd: {:#?}", st.lines(Instant::now()));
        assert_eq!(st.state, ServerState::Ready, "{st:?}");
        let sr = 48_000u32;
        let mut x = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().subsec_nanos() | 1;
        let mut lp = 0f32;
        let track: Arc<Vec<f32>> = Arc::new((0..sr as usize * 40).flat_map(|i| {
            x = x.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            lp = lp * 0.97 + ((x >> 16) as f32 / 32768.0 - 1.0) * 0.06;
            let v = (i as f32 * 220.0 * std::f32::consts::TAU / sr as f32).sin() * 0.3 + lp;
            [v, v * 0.9]
        }).collect());
        for n in [4usize, 3] {
            let head = Arc::new(AtomicU64::new(sr as u64 * 20 * 2));
            let job = Arc::new(Job { playhead: Some(Arc::clone(&head)), ..Default::default() });
            let (j, t) = (Arc::clone(&job), Arc::clone(&track));
            let t0 = Instant::now();
            let h = std::thread::spawn(move || load(addr, &t, sr, n, &j));
            let at = sr as usize * 20 * 2;
            while !job.bank.get().is_some_and(|b| b.range_ready(at..at + sr as usize * 2 * 4)) {
                assert!(!h.is_finished(), "{n} stems: none: {:?}", h.join().unwrap().map(|b| b.is_some()));
                assert!(t0.elapsed() < Duration::from_secs(120), "{n} stems: none at the playhead");
                std::thread::sleep(Duration::from_millis(20));
            }
            eprintln!("stemd, {n} stems: stems at the playhead (20 s) after {:.2}s", t0.elapsed().as_secs_f32());
            let bank = h.join().unwrap().unwrap().expect("stems");
            eprintln!("stemd, {n} stems: whole 40 s track after {:.1}s", t0.elapsed().as_secs_f32());
            assert!(bank.complete());
            assert_eq!(bank.count(), n);
            assert_eq!(&*bank.labels, if n == 4 { &stems::FOUR[..] } else { &stems::THREE[..] });
            // The stems sum to the mix (as it went through 44.1 kHz and back).
            let back = crate::audio::resample_interleaved(&crate::audio::resample_interleaved(&track, 2, sr, RATE).unwrap(), 2, RATE, sr).unwrap();
            let lv: Vec<Vec<f32>> = (0..n).map(|k| bank.stem_levels(k)).collect();
            let skip = sr as usize;
            let worst = (skip..track.len() - skip).map(|i| (lv.iter().map(|l| l[i]).sum::<f32>() - back[i]).abs()).fold(0f32, f32::max);
            assert!(worst < 3e-3, "{n} stems don't sum to the mix: off by {worst}");
            // The server's parts came through (not everything in drums).
            let rms = |l: &[f32]| (l.iter().map(|v| v * v).sum::<f32>() / l.len() as f32).sqrt();
            let shares: Vec<f32> = lv.iter().map(|l| rms(l)).collect();
            eprintln!("stemd, {n} stems: rms {shares:?}");
            assert!(shares[1..].iter().any(|r| *r > 0.01), "{n} stems: nothing but drums");
        }
    }

    /// OpenDeck → OpenDeck through stemd sessions: a deck playing a track
    /// (at 44.1 and at 48 kHz) 10 s in gets stems from another OpenDeck's
    /// stemd server, the ones at its playhead before the split is done,
    /// then the whole track; drums rebuilt from the mix land where the
    /// model put them.  The server runs the app's own splitter path with a
    /// stand-in model that follows the playhead page by page, as the real
    /// split does.
    #[test]
    fn a_deck_plays_stems_from_another_opendecks_stemd_session() {
        static LOCAL: AtomicBool = AtomicBool::new(false);
        let fake: crate::livestems::SplitFn = Arc::new(|t, job, bank| {
            let ps = stems::PAGE;
            let n = t.len().div_ceil(ps);
            let mut done = vec![false; n];
            while let Some(p) = {
                let at = (job.playhead.as_ref().unwrap().load(Ordering::Relaxed) as usize / ps).min(n - 1);
                (at..n).chain(0..at).find(|&p| !done[p])
            } {
                if job.cancel.load(Ordering::Relaxed) { anyhow::bail!("cancelled"); }
                let (a, b) = (p * ps, ((p + 1) * ps).min(t.len()));
                let q = |k: f32| -> Vec<i16> { t[a..b].iter().map(|v| (v * k / SPLIT_SCALE * 32768.0).round() as i16).collect() };
                bank.write(a, [&q(0.5), &q(0.25), &q(0.25)]);
                done[p] = true;
                if p % 8 == 0 { std::thread::sleep(Duration::from_millis(4)); }
            }
            Ok(())
        });
        let resample: opendeck_stemd::Resample = Arc::new(|x, f, t| crate::audio::resample_interleaved(x, 2, f, t).unwrap());
        let srv = opendeck_stemd::start(opendeck_stemd::Config { port: 0, advertise: false, resample, version: "test".into() },
                                        Arc::new(crate::stemdsrv::ModelSplitter::with(fake, &LOCAL))).unwrap();
        let addr: SocketAddr = format!("127.0.0.1:{}", srv.port).parse().unwrap();
        for deck_sr in [44_100u32, 48_000] {
            let frames = deck_sr as usize * 40;
            let mut x = 7u32; let mut lp = 0f32;
            let track: Arc<Vec<f32>> = Arc::new((0..frames).flat_map(|_| {
                x = x.wrapping_mul(1_103_515_245).wrapping_add(12_345);
                lp = lp * 0.97 + ((x >> 16) as f32 / 32768.0 - 1.0) * 0.06;   // nothing above ~20 kHz (the model runs at 44.1)
                [lp, lp * 0.9]
            }).collect());
            let head = Arc::new(AtomicU64::new((deck_sr as u64 * 10) * 2));
            let job = Arc::new(Job { playhead: Some(Arc::clone(&head)), ..Default::default() });
            let (j, t) = (Arc::clone(&job), Arc::clone(&track));
            // OpenDeck's own server folds bass and other into harmonics: a
            // deck set to four stems gets three from it.
            let n = if deck_sr == 48_000 { 4 } else { 3 };
            let h = std::thread::spawn(move || load(addr, &t, deck_sr, n, &j));
            let t0 = Instant::now();
            let at = deck_sr as usize * 10 * 2;
            while !job.bank.get().is_some_and(|b| b.range_ready(at..at + deck_sr as usize * 2 * 2)) {
                assert!(t0.elapsed() < Duration::from_secs(20) && !h.is_finished(), "no stems at the playhead");
                std::thread::sleep(Duration::from_millis(5));
            }
            let early = job.bank.get().unwrap().clone();
            let bank = h.join().unwrap().unwrap().expect("stems");
            assert!(Arc::ptr_eq(&early, &bank) && bank.complete());
            assert_eq!(bank.count(), 3, "{deck_sr} Hz");
            let d = bank.stem_levels(0);
            let skip = deck_sr as usize;   // the resampler's edges
            // What the stems can be: the track through the model's rate and back.
            let back = crate::audio::resample_interleaved(&crate::audio::resample_interleaved(&track, 2, deck_sr, RATE).unwrap(), 2, RATE, deck_sr).unwrap();
            let worst = back.iter().zip(&d).skip(skip).take(track.len() - 2 * skip).map(|(m, d)| (m * 0.5 - d).abs()).fold(0f32, f32::max);
            assert!(worst < 2e-3, "{deck_sr} Hz: drums off by {worst}");
        }
    }
}



//! Sends the feed and the viewer's page to browsers on the local network.
//!
//! HTTP/1.1 (RFC 9110, RFC 9112) on `std` alone, as small as the job allows: `GET` and
//! `HEAD` of a fixed list of names, one connection per request. Anything else is refused
//! before it is looked at, and the body of a request is never read.
//!
//! The page and the 3D machine go out compressed (`gzip`, RFC 1952) to browsers that take it,
//! and a browser keeps the 3D machine for as long as the address holds.
//!
//! Who gets an answer: only addresses of the local network (RFC 1918, RFC 3927 and this
//! machine), and only requests that name the machine by its address, `localhost` or a
//! `.local` name (RFC 6762), so that a web page from elsewhere cannot read the feed by
//! pointing its own name at the lathe (DNS rebinding).
//!
//! Everything lies below a key, `http://192.168.1.5:8080/KEY/`, that each server draws anew
//! and that the QR code on the lathe's screen holds. Whoever has only the address gets
//! nothing but the hint to scan the code (issue #155). The connection is not encrypted: the
//! key keeps out onlookers, not somebody who records the network.

use intuigui_words::tr;
use std::collections::BTreeMap;
use std::io::{ErrorKind, Read, Write};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpListener, TcpStream, UdpSocket};
use std::path::Path;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use flate2::{Compression, write::GzEncoder};

use crate::feed::{FEED_PATH, HEARTBEAT_S, PROGRAM_PATH, ProgramFile, Snapshot, model_path};

/// Connections served at once; the next ones are turned away.
pub const MOST_CONNECTIONS: usize = 32;

/// The port, unless another is asked for: IANA's `http-alt`.
pub const DEFAULT_PORT: u16 = 8080;

const MODEL_KIND: &str = "model/gltf-binary";

const LONGEST_REQUEST: usize = 8 * 1024;
const REQUEST_TIME: Duration = Duration::from_secs(5);
/// How long a write may hang on a phone that went away.
const WRITE_TIME: Duration = Duration::from_secs(5);
const ACCEPT_EVERY: Duration = Duration::from_millis(50);

/// Random bytes in the key: 80 bits, above the 64 bits that OWASP's Session Management Cheat
/// Sheet ("Session ID Entropy") asks for, and short enough to type into a computer.
const KEY_BYTES: usize = 10;

/// Only our own server is spoken to, and no other page may frame it. The page's start
/// script is written into it by trunk, hence `unsafe-inline`.
const CONTENT_POLICY: &str = "default-src 'none'; script-src 'self' 'unsafe-inline' 'wasm-unsafe-eval'; \
     style-src 'unsafe-inline'; connect-src 'self'; img-src 'self' data:; manifest-src 'self'; \
     frame-ancestors 'none'; base-uri 'none'; form-action 'none'";

/// A file on its way to browsers. It is compressed when the first browser asks, not before:
/// the lathe's screen never waits for that.
#[derive(Debug)]
struct File {
    kind: &'static str,
    plain: Arc<[u8]>,
    /// `None` inside where it would not get smaller.
    small: OnceLock<Option<Vec<u8>>>,
}

impl File {
    fn new(kind: &'static str, plain: Arc<[u8]>) -> File {
        File {
            kind,
            plain,
            small: OnceLock::new(),
        }
    }

    fn small(&self) -> Option<&[u8]> {
        let make = || {
            let mut out = GzEncoder::new(Vec::new(), Compression::default());
            out.write_all(&self.plain).ok()?;
            out.finish().ok().filter(|s| s.len() < self.plain.len())
        };
        self.small.get_or_init(make).as_deref()
    }
}

/// The files of the viewer's page, held in memory by name.
#[derive(Debug, Clone, Default)]
pub struct Page {
    files: BTreeMap<String, Arc<File>>,
}

impl Page {
    /// The files directly in `dir`, of the kinds the page consists of.
    pub fn load(dir: &Path) -> Result<Page, String> {
        let say = |e: std::io::Error| format!("{}: {e}", dir.display());
        let mut page = Page::default();
        for f in std::fs::read_dir(dir).map_err(say)? {
            let path = f.map_err(say)?.path();
            if let (Some(name), true) = (path.file_name().and_then(|n| n.to_str()), path.is_file())
            {
                page.add(name, std::fs::read(&path).map_err(say)?);
            }
        }
        if page.files.contains_key("") {
            Ok(page)
        } else {
            Err(format!("{}: no index.html", dir.display()))
        }
    }

    /// Adds one file; kinds the page has no use for are left out.
    pub fn add(&mut self, name: &str, bytes: Vec<u8>) {
        let kind = match name.rsplit('.').next().unwrap_or_default() {
            "html" => "text/html; charset=utf-8",
            "js" => "text/javascript; charset=utf-8",
            "wasm" => "application/wasm",
            "webmanifest" => "application/manifest+json",
            "png" => "image/png",
            "svg" => "image/svg+xml",
            _ => return,
        };
        let path = if name == "index.html" { "" } else { name };
        self.files
            .insert(path.into(), Arc::new(File::new(kind, bytes.into())));
    }
}

/// The shapes of the 3D machine as files (glTF 2.0, binary).
#[derive(Debug, Clone)]
pub struct Shapes {
    /// Small enough to be fetched at once.
    pub first: Arc<[u8]>,
    /// The same shapes for a view that comes close, once they are made.
    pub fine: Option<Arc<[u8]>>,
}

/// The shapes of a revision, ready to be sent.
#[derive(Debug, Clone)]
struct Model {
    revision: u64,
    first: Arc<File>,
    fine: Option<Arc<File>>,
}

impl Model {
    fn new(revision: u64, shapes: &Shapes, had: Option<Model>) -> Model {
        let had = had.filter(|h| h.revision == revision);
        // the same file again is compressed already
        let file = |new: &Arc<[u8]>, had: Option<Arc<File>>| {
            had.filter(|f| Arc::ptr_eq(&f.plain, new))
                .unwrap_or_else(|| Arc::new(File::new(MODEL_KIND, new.clone())))
        };
        let (first, fine) = had.map_or((None, None), |h| (Some(h.first), h.fine));
        Model {
            revision,
            first: file(&shapes.first, first),
            fine: shapes.fine.as_ref().map(|f| file(f, fine)),
        }
    }

    /// The file at `path`.
    fn at(self, path: &str) -> Option<Arc<File>> {
        if path == model_path(self.revision, false) {
            return Some(self.first);
        }
        self.fine
            .filter(|_| path == model_path(self.revision, true))
    }
}

/// What the operator's screen last published. Written by it, read by the connections.
#[derive(Debug)]
struct Latest {
    /// The snapshot as JSON; empty before the first one.
    json: String,
    /// Counts the changes.
    change: u64,
    reported: Instant,
    program: Arc<str>,
    revision: u64,
    /// The shapes of the 3D machine and their revision.
    model: Option<Model>,
    connections: usize,
    /// Those of them that follow the feed.
    viewers: usize,
    stop: bool,
}

#[derive(Debug)]
struct Shared {
    key: String,
    latest: Mutex<Latest>,
    changed: Condvar,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, Latest> {
        self.latest.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// A running server. Dropping it ends it and every connection.
#[derive(Debug)]
pub struct Server {
    shared: Arc<Shared>,
    address: SocketAddr,
    accepting: Option<JoinHandle<()>>,
}

impl Server {
    /// Serves `page` and the feed at `address`.
    pub fn start(address: SocketAddr, page: Page) -> Result<Server, String> {
        let say = |e: std::io::Error| match e.kind() {
            ErrorKind::AddrInUse => tr!(
                "port {} is in use by another program on this computer",
                address.port()
            ),
            _ => format!("{address}: {e}"),
        };
        let listener = TcpListener::bind(address).map_err(say)?;
        listener.set_nonblocking(true).map_err(say)?;
        let address = listener.local_addr().map_err(say)?;
        let key = new_key().map_err(|e| format!("{address}: {e}"))?;
        let shared = Arc::new(Shared {
            key,
            latest: Mutex::new(Latest {
                json: String::new(),
                change: 0,
                reported: Instant::now(),
                program: "".into(),
                revision: 0,
                model: None,
                connections: 0,
                viewers: 0,
                stop: false,
            }),
            changed: Condvar::new(),
        });
        let accepting = {
            let shared = shared.clone();
            let page = Arc::new(page);
            std::thread::Builder::new()
                .name("viewer".into())
                .spawn(move || accept(&listener, &shared, &page))
                .map_err(say)?
        };
        Ok(Server {
            shared,
            address,
            accepting: Some(accepting),
        })
    }

    /// Where it listens.
    pub fn address(&self) -> SocketAddr {
        self.address
    }

    /// The key: everything served lies below `/KEY/`. Another one for every server.
    pub fn key(&self) -> &str {
        &self.shared.key
    }

    /// How many viewers follow the feed now.
    pub fn viewers(&self) -> usize {
        self.shared.lock().viewers
    }

    /// Publishes what the lathe's screen shows now, the text of the loaded program, and the
    /// shapes that belong to the snapshot's 3D machine. Never waits for a viewer.
    pub fn publish(&self, mut snapshot: Snapshot, program: Option<&str>, shapes: Option<&Shapes>) {
        let mut latest = self.shared.lock();
        let had = latest.model.take();
        latest.model = snapshot.machine_3d.as_mut().zip(shapes).map(|(m, shapes)| {
            m.fine = shapes.fine.is_some();
            Model::new(m.revision, shapes, had)
        });
        latest.reported = Instant::now();
        if let Some(text) = program {
            if *latest.program != *text || latest.revision == 0 {
                latest.program = text.into();
                latest.revision += 1;
            }
            snapshot.program = Some(ProgramFile {
                revision: latest.revision,
            });
        }
        // Numbers, texts and lists only: this cannot fail.
        let json = serde_json::to_string(&snapshot).unwrap_or_default();
        if json != latest.json {
            latest.json = json;
            latest.change += 1;
            self.shared.changed.notify_all();
        }
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.shared.lock().stop = true;
        self.shared.changed.notify_all();
        if let Some(t) = self.accepting.take() {
            let _ = t.join();
        }
    }
}

/// This machine's address in the local network, as its route to other networks gives it.
/// Nothing is sent: connecting a UDP socket only picks the route.
pub fn local_address() -> Option<Ipv4Addr> {
    let s = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).ok()?;
    // TEST-NET-1 (RFC 5737), an address nobody has.
    s.connect((Ipv4Addr::new(192, 0, 2, 1), 9)).ok()?;
    match s.local_addr().ok()?.ip() {
        IpAddr::V4(a) if !a.is_loopback() && !a.is_unspecified() => Some(a),
        _ => None,
    }
}

/// A key nobody can guess, in the letters of base32 (RFC 4648 section 6) in lower case: no
/// digit in it looks like a letter.
fn new_key() -> Result<String, getrandom::Error> {
    const LETTERS: &[u8; 32] = b"abcdefghijklmnopqrstuvwxyz234567";
    let mut random = [0; KEY_BYTES];
    getrandom::fill(&mut random)?;
    Ok(random
        .chunks(5)
        .flat_map(|five| {
            let bits = five.iter().fold(0_u64, |b, x| b << 8 | u64::from(*x));
            (0..8)
                .rev()
                .map(move |i| char::from(LETTERS[(bits >> (5 * i) & 31) as usize]))
        })
        .collect())
}

/// What `path` names below the key, without the `/` before it; `None` without the right key.
/// `Some(None)` for the key alone, to which the last `/` is missing.
fn below<'a>(path: &'a str, key: &str) -> Option<Option<&'a str>> {
    let path = path.strip_prefix('/')?;
    let (given, rest) = match path.split_once('/') {
        Some((given, rest)) => (given, Some(rest)),
        None => (path, None),
    };
    // Every byte is looked at, so that the time taken does not tell how many were right.
    let differs = given
        .bytes()
        .zip(key.bytes())
        .fold(0, |d, (a, b)| d | (a ^ b));
    (given.len() == key.len() && differs == 0).then_some(rest)
}

fn accept(listener: &TcpListener, shared: &Arc<Shared>, page: &Arc<Page>) {
    loop {
        if shared.lock().stop {
            return;
        }
        let Ok((stream, from)) = listener.accept() else {
            std::thread::sleep(ACCEPT_EVERY);
            continue;
        };
        if !is_local(from.ip()) {
            continue;
        }
        let guard = Connection::new(shared.clone());
        let page = page.clone();
        // A connection that gets no thread is closed, like one too many.
        let _ = std::thread::Builder::new()
            .name("viewer connection".into())
            .spawn(move || {
                // An error here is a phone that went away.
                let _ = serve(stream, &guard, &page);
            });
    }
}

/// Counts itself among the connections as long as it lives.
struct Connection {
    shared: Arc<Shared>,
    too_many: bool,
}

impl Connection {
    fn new(shared: Arc<Shared>) -> Connection {
        let too_many = {
            let mut latest = shared.lock();
            latest.connections += 1;
            latest.connections > MOST_CONNECTIONS
        };
        Connection { shared, too_many }
    }
}

impl Drop for Connection {
    fn drop(&mut self) {
        self.shared.lock().connections -= 1;
    }
}

/// Counts itself among the viewers as long as it lives.
struct Viewer<'a>(&'a Shared);

impl<'a> Viewer<'a> {
    fn new(shared: &'a Shared) -> Viewer<'a> {
        shared.lock().viewers += 1;
        Viewer(shared)
    }
}

impl Drop for Viewer<'_> {
    fn drop(&mut self) {
        self.0.lock().viewers -= 1;
    }
}

/// Whether an address belongs to the local network or this machine.
fn is_local(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(a) => a.is_loopback() || a.is_private() || a.is_link_local(),
        IpAddr::V6(a) => a.is_loopback(),
    }
}

/// Whether a `Host` header names the machine directly, see the module's text.
fn is_our_host(host: &str) -> bool {
    let name = match host.rsplit_once(':') {
        Some((name, port)) if port.bytes().all(|b| b.is_ascii_digit()) => name,
        _ => host,
    };
    name.parse::<Ipv4Addr>().is_ok()
        || name.eq_ignore_ascii_case("localhost")
        || name.to_ascii_lowercase().ends_with(".local")
}

/// The head of a request, up to its empty line.
fn read_head(stream: &mut TcpStream) -> std::io::Result<String> {
    let until = Instant::now() + REQUEST_TIME;
    let mut head = Vec::new();
    let mut buffer = [0; 1024];
    loop {
        let left = until.saturating_duration_since(Instant::now());
        if left.is_zero() || head.len() > LONGEST_REQUEST {
            return Err(ErrorKind::InvalidData.into());
        }
        stream.set_read_timeout(Some(left))?;
        let n = stream.read(&mut buffer)?;
        if n == 0 {
            return Err(ErrorKind::UnexpectedEof.into());
        }
        head.extend_from_slice(&buffer[..n]);
        if let Some(end) = head.windows(4).position(|w| w == b"\r\n\r\n") {
            head.truncate(end);
            return String::from_utf8(head).map_err(|_| ErrorKind::InvalidData.into());
        }
    }
}

fn header<'a>(head: &'a str, name: &str) -> Option<&'a str> {
    head.split("\r\n").skip(1).find_map(|l| {
        let (n, v) = l.split_once(':')?;
        n.eq_ignore_ascii_case(name).then(|| v.trim())
    })
}

/// Whether an `Accept-Encoding` header takes `gzip` (RFC 9110 section 12.5.3): named itself or
/// by `*`, and not with a weight of 0 (section 12.4.2).
fn takes_gzip(accepted: &str) -> bool {
    let weight = |name: &str| {
        accepted.split(',').find_map(|one| {
            let mut words = one.split(';').map(str::trim);
            let coding = words.next()?;
            // the old name of the same, section 8.4.1.3
            let is = coding.eq_ignore_ascii_case(name)
                || (name == "gzip" && coding.eq_ignore_ascii_case("x-gzip"));
            let q = words.find_map(|w| {
                let (n, v) = w.split_once('=')?;
                n.eq_ignore_ascii_case("q")
                    .then(|| v.trim().parse::<f64>().unwrap_or(0.0))
            });
            is.then(|| q.unwrap_or(1.0))
        })
    };
    weight("gzip")
        .or_else(|| weight("*"))
        .is_some_and(|q| q > 0.0)
}

fn serve(mut stream: TcpStream, connection: &Connection, page: &Page) -> std::io::Result<()> {
    stream.set_nonblocking(false)?;
    stream.set_write_timeout(Some(WRITE_TIME))?;
    stream.set_nodelay(true)?;
    let head = read_head(&mut stream)?;
    let mut words = head.split("\r\n").next().unwrap_or_default().split(' ');
    let (method, target) = (
        words.next().unwrap_or_default(),
        words.next().unwrap_or_default(),
    );
    let with_body = match method {
        "GET" => true,
        "HEAD" => false,
        _ => {
            let why = "This page only shows the lathe. It takes no commands.\n";
            return answer(&mut stream, "405 Method Not Allowed", why, true);
        }
    };
    if !header(&head, "host").is_some_and(is_our_host) {
        let why = "Open this page by the lathe's address.\n";
        return answer(&mut stream, "421 Misdirected Request", why, with_body);
    }
    if connection.too_many {
        let why = "Too many viewers at once.\n";
        return answer(&mut stream, "503 Service Unavailable", why, with_body);
    }
    let takes_gzip = header(&head, "accept-encoding").is_some_and(takes_gzip);
    let shared = &connection.shared;
    let path = target.split('?').next().unwrap_or_default();
    let path = match below(path, &shared.key) {
        Some(Some(path)) => path,
        Some(None) => return to_the_page(&mut stream, &shared.key),
        None => {
            let why = "Scan the code on the lathe's screen to watch. It changes every time.\n";
            return answer(&mut stream, "403 Forbidden", why, with_body);
        }
    };
    match path {
        FEED_PATH if with_body => feed(&mut stream, shared),
        FEED_PATH => send(&mut stream, "200 OK", "text/event-stream", None, &[], false),
        PROGRAM_PATH => {
            let text = shared.lock().program.clone();
            let kind = "text/plain; charset=utf-8";
            send(
                &mut stream,
                "200 OK",
                kind,
                Some(text.len()),
                text.as_bytes(),
                with_body,
            )
        }
        path if path.ends_with(".glb") => {
            let model = shared.lock().model.clone();
            match model.and_then(|m| m.at(path)) {
                Some(file) => send_file(&mut stream, &file, KEEP, takes_gzip, with_body),
                None => answer(&mut stream, "404 Not Found", "Not here.\n", with_body),
            }
        }
        path => match page.files.get(path) {
            Some(file) => send_file(&mut stream, file, FORGET, takes_gzip, with_body),
            None => answer(&mut stream, "404 Not Found", "Not here.\n", with_body),
        },
    }
}

/// Sends a browser from `/KEY` to `/KEY/`, where the page's own links are right (RFC 9110
/// section 15.4.9).
fn to_the_page(stream: &mut TcpStream, key: &str) -> std::io::Result<()> {
    write!(
        stream,
        "HTTP/1.1 308 Permanent Redirect\r\nLocation: /{key}/\r\nContent-Length: 0\r\n\
         Connection: close\r\nCache-Control: no-store\r\nReferrer-Policy: no-referrer\r\n\r\n"
    )?;
    stream.flush()
}

fn answer(stream: &mut TcpStream, code: &str, why: &str, with_body: bool) -> std::io::Result<()> {
    let kind = "text/plain; charset=utf-8";
    send(
        stream,
        code,
        kind,
        Some(why.len()),
        why.as_bytes(),
        with_body,
    )
}

/// Sends one of our files, compressed where that is taken and helps.
fn send_file(
    stream: &mut TcpStream,
    file: &File,
    keep: &str,
    takes_gzip: bool,
    with_body: bool,
) -> std::io::Result<()> {
    let small = takes_gzip.then(|| file.small()).flatten();
    // `Vary`: what is kept for one browser is not given to another that takes no `gzip`
    // (RFC 9110 section 12.5.5).
    let more = match small {
        Some(_) => format!("{keep}Vary: Accept-Encoding\r\nContent-Encoding: gzip\r\n"),
        None => format!("{keep}Vary: Accept-Encoding\r\n"),
    };
    let body = small.unwrap_or(&file.plain);
    let length = Some(body.len());
    send_with(stream, "200 OK", file.kind, length, &more, body, with_body)
}

/// After an update of the package the phone gets the new page.
const FORGET: &str = "Cache-Control: no-store\r\n";

/// Other shapes come under another address: the revision is in the name, and every server draws
/// a new key. So the browser may keep them and need not ask (RFC 9111 section 5.2.2, RFC 8246).
const KEEP: &str = "Cache-Control: private, max-age=86400, immutable\r\n";

fn send(
    stream: &mut TcpStream,
    code: &str,
    kind: &str,
    length: Option<usize>,
    body: &[u8],
    with_body: bool,
) -> std::io::Result<()> {
    send_with(stream, code, kind, length, FORGET, body, with_body)
}

fn send_with(
    stream: &mut TcpStream,
    code: &str,
    kind: &str,
    length: Option<usize>,
    more: &str,
    body: &[u8],
    with_body: bool,
) -> std::io::Result<()> {
    let length = length.map_or_else(String::new, |n| format!("Content-Length: {n}\r\n"));
    let allow = if code.starts_with("405") {
        "Allow: GET, HEAD\r\n"
    } else {
        ""
    };
    write!(
        stream,
        "HTTP/1.1 {code}\r\nContent-Type: {kind}\r\n{length}{allow}{more}Connection: close\r\n\
         X-Content-Type-Options: nosniff\r\n\
         Referrer-Policy: no-referrer\r\nCross-Origin-Resource-Policy: same-origin\r\n\
         Content-Security-Policy: {CONTENT_POLICY}\r\n\r\n"
    )?;
    if with_body {
        stream.write_all(body)?;
    }
    stream.flush()
}

/// Sends the newest snapshot whenever it changes, and once per heartbeat. A slow phone
/// skips snapshots; it never gets a backlog.
fn feed(stream: &mut TcpStream, shared: &Shared) -> std::io::Result<()> {
    let _viewer = Viewer::new(shared);
    send(stream, "200 OK", "text/event-stream", None, &[], false)?;
    let mut sent = 0;
    loop {
        let (json, age) = {
            let latest = shared.lock();
            let (latest, _) = shared
                .changed
                .wait_timeout_while(latest, Duration::from_secs_f64(HEARTBEAT_S), |l| {
                    !l.stop && l.change == sent
                })
                .unwrap_or_else(PoisonError::into_inner);
            if latest.stop {
                return Ok(());
            }
            sent = latest.change;
            (latest.json.clone(), latest.reported.elapsed())
        };
        if json.is_empty() {
            // A comment: keeps the connection known to be alive.
            write!(stream, ":\n\n")?;
        } else {
            // A `feed::Update`, around the snapshot that is JSON already.
            write!(
                stream,
                "data: {{\"age_s\":{:.3},\"snapshot\":{json}}}\n\n",
                age.as_secs_f64()
            )?;
        }
        stream.flush()?;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Reference: RFC 1918 section 3 (private addresses), RFC 3927 (link-local).
    #[test]
    fn only_the_local_network_is_answered() {
        for (ip, local) in [
            ("127.0.0.1", true),
            ("10.255.255.255", true),
            ("172.16.0.1", true),
            ("172.31.255.255", true),
            ("172.32.0.1", false),
            ("192.168.178.20", true),
            ("169.254.7.7", true),
            ("192.169.0.1", false),
            ("8.8.8.8", false),
        ] {
            let parsed: IpAddr = ip.parse().unwrap_or_else(|e| panic!("{e}"));
            assert_eq!(is_local(parsed), local, "{ip}");
        }
    }

    // Reference: RFC 4648 section 6 (the base32 alphabet, 8 letters for 5 bytes) and OWASP's
    // Session Management Cheat Sheet (64 bits of entropy at least).
    #[test]
    fn every_key_is_new_and_long_enough() {
        let keys: std::collections::BTreeSet<String> = (0..1000)
            .map(|_| new_key().unwrap_or_else(|e| panic!("{e}")))
            .collect();
        assert_eq!(keys.len(), 1000);
        let mut letters = std::collections::BTreeSet::new();
        for k in &keys {
            assert!(k.len() * 5 >= 64, "{k}");
            letters.extend(k.chars());
        }
        let alphabet = ('a'..='z').chain('2'..='7');
        assert_eq!(letters, alphabet.collect());
    }

    // No outside reference: what counts as the right key.
    #[test]
    fn only_the_whole_key_opens() {
        for (path, inside) in [
            ("/abc/", Some(Some(""))),
            ("/abc/feed", Some(Some("feed"))),
            ("/abc/../x", Some(Some("../x"))),
            ("/abc", Some(None)),
            ("/ab/feed", None),
            ("/abcd/feed", None),
            ("/abd/feed", None),
            ("/ABC/feed", None),
            ("//feed", None),
            ("/feed", None),
            ("abc/", None),
            ("/", None),
            ("", None),
        ] {
            assert_eq!(below(path, "abc"), inside, "{path}");
        }
    }

    // Reference: RFC 9110 section 12.5.3, its own examples, and section 12.4.2 (`q=0`).
    #[test]
    fn gzip_goes_only_to_who_takes_it() {
        for (accepted, taken) in [
            ("compress, gzip", true),
            ("", false),
            ("*", true),
            ("compress;q=0.5, gzip;q=1.0", true),
            ("gzip;q=1.0, identity; q=0.5, *;q=0", true),
            ("gzip, deflate, br, zstd", true),
            ("GZIP", true),
            ("gzip;q=0", false),
            ("gzip; q=0.000, *", false),
            ("identity", false),
            ("br", false),
        ] {
            assert_eq!(takes_gzip(accepted), taken, "{accepted}");
        }
    }

    // Reference: RFC 9110 section 7.2 (Host), RFC 6762 section 3 (`.local`).
    #[test]
    fn only_the_machine_s_own_names_are_taken() {
        for h in [
            "192.168.1.5:8080",
            "192.168.1.5",
            "localhost:8080",
            "lathe.local:8080",
        ] {
            assert!(is_our_host(h), "{h}");
        }
        for h in [
            "evil.example:8080",
            "192.168.1.5.evil.example",
            "",
            "local",
            "localhost.evil.example",
        ] {
            assert!(!is_our_host(h), "{h}");
        }
    }
}

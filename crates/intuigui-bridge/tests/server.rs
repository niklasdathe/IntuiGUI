//! The server, spoken to over a real connection as a browser (or somebody up to no good)
//! would.

use std::io::{Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpStream};
use std::time::{Duration, Instant};

use intuigui_bridge::feed::{HEARTBEAT_S, Machine3d, Snapshot, Update, model_path};
use intuigui_bridge::server::{MOST_CONNECTIONS, Page, Server, Shapes};

fn server() -> Server {
    let mut page = Page::default();
    page.add("index.html", b"<!DOCTYPE html>".to_vec());
    page.add("viewer.wasm", vec![0, 0x61, 0x73, 0x6d]);
    page.add("secret.key", b"never".to_vec());
    Server::start(SocketAddr::from((Ipv4Addr::LOCALHOST, 0)), page)
        .unwrap_or_else(|e| panic!("{e}"))
}

fn send(s: &Server, request: &str) -> TcpStream {
    let mut c = TcpStream::connect(s.address()).unwrap_or_else(|e| panic!("{e}"));
    c.set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap_or_else(|e| panic!("{e}"));
    c.write_all(request.as_bytes())
        .unwrap_or_else(|e| panic!("{e}"));
    c
}

/// Status line and headers, and the body.
fn ask(s: &Server, request: &str) -> (String, Vec<u8>) {
    let mut all = Vec::new();
    // The server may close while a body it never reads is still on its way.
    let _ = send(s, request).read_to_end(&mut all);
    let end = all
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .unwrap_or_else(|| panic!("no head: {all:?}"));
    let head = String::from_utf8_lossy(&all[..end]).into_owned();
    (head, all[end + 4..].to_vec())
}

/// `path` below the key, as the page's own links go.
fn get(s: &Server, path: &str) -> (String, Vec<u8>) {
    get_bare(s, &format!("/{}{path}", s.key()))
}

/// `path` as somebody asks who knows only the address.
fn get_bare(s: &Server, path: &str) -> (String, Vec<u8>) {
    ask(
        s,
        &format!("GET {path} HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n"),
    )
}

/// Reads events as WHATWG HTML, "Server-sent events", section "Parsing an event stream",
/// says: `data:` lines up to an empty line are one event, a line starting with `:` is a
/// comment.
struct Events(TcpStream, Vec<u8>);

impl Events {
    fn open(s: &Server) -> Events {
        let mut e = Events(
            send(
                s,
                &format!("GET /{}/feed HTTP/1.1\r\nHost: localhost\r\n\r\n", s.key()),
            ),
            Vec::new(),
        );
        let head = e.block().unwrap_or_else(|| panic!("no answer"));
        assert!(head.starts_with("HTTP/1.1 200 "), "{head}");
        assert!(head.contains("Content-Type: text/event-stream"), "{head}");
        e
    }

    /// Up to the next empty line; `None` when the server has closed.
    fn block(&mut self) -> Option<String> {
        loop {
            for (gap, skip) in [(&b"\r\n\r\n"[..], 4), (&b"\n\n"[..], 2)] {
                if let Some(i) = self.1.windows(gap.len()).position(|w| w == gap) {
                    let rest = self.1.split_off(i + skip);
                    let block = std::mem::replace(&mut self.1, rest);
                    return Some(String::from_utf8_lossy(&block[..i]).into_owned());
                }
            }
            let mut buffer = [0; 4096];
            match self.0.read(&mut buffer).unwrap_or_else(|e| panic!("{e}")) {
                0 => return None,
                n => self.1.extend_from_slice(&buffer[..n]),
            }
        }
    }

    fn next(&mut self) -> Option<Update> {
        loop {
            let block = self.block()?;
            let data: Vec<&str> = block
                .lines()
                .filter_map(|l| l.strip_prefix("data:"))
                .map(|d| d.strip_prefix(' ').unwrap_or(d))
                .collect();
            if !data.is_empty() {
                return Some(Update::parse(&data.join("\n")).unwrap_or_else(|e| panic!("{e}")));
            }
        }
    }
}

fn snapshot(text: &str) -> Snapshot {
    Snapshot::new(Err(text.into()))
}

// Reference: RFC 9110 sections 9.1 (methods), 15.5.6 (405 with an `Allow` field) and 9.2.1
// (GET and HEAD are the safe, read-only methods).
#[test]
fn only_reading_is_allowed() {
    let s = server();
    for method in [
        "POST", "PUT", "DELETE", "PATCH", "OPTIONS", "CONNECT", "get",
    ] {
        for path in ["/", "/feed", "/program", "/command"] {
            let (head, _) = ask(
                &s,
                &format!(
                    "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Length: 2\r\n\r\n{{}}"
                ),
            );
            assert!(head.starts_with("HTTP/1.1 405 "), "{method} {path}: {head}");
            assert!(head.contains("\r\nAllow: GET, HEAD\r\n"), "{head}");
        }
    }
    let (head, body) = ask(
        &s,
        &format!("HEAD /{}/ HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n", s.key()),
    );
    assert!(head.contains("Content-Length: 15"), "{head}");
    assert!(body.is_empty());
}

// Reference: RFC 6455 section 4.2.2: a server agrees to a WebSocket, a two-way channel,
// with 101 only. The feed answers as a plain one-way stream.
#[test]
fn the_feed_cannot_be_turned_into_a_two_way_channel() {
    let s = server();
    let mut c = send(
        &s,
        &format!(
            "GET /{}/feed HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: Upgrade\r\n\
             Upgrade: websocket\r\nSec-WebSocket-Version: 13\r\n\
             Sec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\n\r\n",
            s.key()
        ),
    );
    let mut first = [0; 13];
    c.read_exact(&mut first).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(&first, b"HTTP/1.1 200 ");
}

// Reference: IANA media types (text/html, application/wasm) and RFC 9110 section 15.5.5
// (404). Only the page's own files are there, whatever the path tries.
#[test]
fn only_the_page_s_files_are_served() {
    let s = server();
    let (head, body) = get(&s, "/");
    assert!(head.starts_with("HTTP/1.1 200 "), "{head}");
    assert!(head.contains("Content-Type: text/html"), "{head}");
    assert_eq!(body, b"<!DOCTYPE html>");
    let (head, _) = get(&s, "/viewer.wasm");
    assert!(head.contains("Content-Type: application/wasm"), "{head}");
    for path in [
        "/secret.key",
        "/../Cargo.toml",
        "/%2e%2e/Cargo.toml",
        "//etc/passwd",
        "/etc/passwd",
        "//",
    ] {
        let (head, _) = get(&s, path);
        assert!(head.starts_with("HTTP/1.1 404 "), "{path}: {head}");
    }
}

// Reference: RFC 9110 sections 15.5.4 (403) and 15.4.9 (308), and the key the server itself
// says: without it nothing of the lathe or the page is given out, whatever is asked for.
#[test]
fn without_the_key_there_is_nothing_to_see() {
    let s = server();
    s.publish(snapshot("private"), Some("private"), None);
    let key = s.key();
    let other = server();
    assert_ne!(key, other.key());
    for path in [
        "/".to_string(),
        "/feed".into(),
        "/program".into(),
        "/viewer.wasm".into(),
        format!("/feed?{key}"),
        format!("/?key={key}"),
        format!("//{key}/feed"),
        format!("/{}/feed", other.key()),
        format!("/{}/feed", &key[1..]),
        format!("/{key}{key}/feed"),
        format!("/{}/feed", key.to_uppercase()),
    ] {
        let (head, body) = get_bare(&s, &path);
        assert!(head.starts_with("HTTP/1.1 403 "), "{path}: {head}");
        let body = String::from_utf8_lossy(&body);
        assert!(body.contains("Scan the code"), "{body}");
        for told in [&head, &*body] {
            assert!(!told.contains("private") && !told.contains(key), "{told}");
        }
    }
    let (head, _) = get_bare(&s, &format!("/{key}"));
    assert!(head.starts_with("HTTP/1.1 308 "), "{head}");
    assert!(head.contains(&format!("Location: /{key}/\r\n")), "{head}");
}

// Reference: RFC 9110 section 15.5.20 (421 Misdirected Request): the request names a host
// this server does not answer for. It keeps web pages from elsewhere out (DNS rebinding).
#[test]
fn a_foreign_host_name_gets_nothing() {
    let s = server();
    s.publish(snapshot("private"), None, None);
    for host in ["Host: evil.example:8080\r\n", ""] {
        for path in ["/", "/feed", "/program"] {
            let path = format!("/{}{path}", s.key());
            let (head, body) = ask(&s, &format!("GET {path} HTTP/1.1\r\n{host}\r\n"));
            assert!(head.starts_with("HTTP/1.1 421 "), "{head}");
            assert!(!String::from_utf8_lossy(&body).contains("private"));
        }
    }
}

// Reference: WHATWG HTML, "Server-sent events" (parsed above as it says).
#[test]
fn a_viewer_gets_every_change_and_the_program() {
    let s = server();
    s.publish(snapshot("one"), Some("G0 X10\nM2"), None);
    let mut e = Events::open(&s);
    let first = e.next().unwrap_or_else(|| panic!("closed"));
    assert_eq!(first.snapshot.status, Err("one".into()));
    let revision = first.snapshot.program.map(|p| p.revision);
    assert_eq!(get(&s, "/program?revision=1").1, b"G0 X10\nM2");

    s.publish(snapshot("two"), Some("G0 X10\nM2"), None);
    let second = e.next().unwrap_or_else(|| panic!("closed"));
    assert_eq!(second.snapshot.status, Err("two".into()));
    assert_eq!(second.snapshot.program.map(|p| p.revision), revision);

    s.publish(snapshot("two"), Some("G0 X20\nM2"), None);
    let third = e.next().unwrap_or_else(|| panic!("closed"));
    assert_ne!(third.snapshot.program.map(|p| p.revision), revision);
    assert_eq!(get(&s, "/program").1, b"G0 X20\nM2");
}

fn shown(revision: u64) -> Machine3d {
    Machine3d {
        revision,
        moves: vec![[0.0; 12]],
        up: [1.0, 0.0, 0.0],
        centre: [0.0; 3],
        radius: 1.0,
        bar_diameter: 30,
        simplified: true,
        station: None,
        fine: false,
    }
}

fn first(file: &[u8]) -> Shapes {
    Shapes {
        first: file.into(),
        fine: None,
    }
}

// No outside reference: finer shapes are named in the feed once they are there, under the
// revision of the first ones, which stay as they are.
#[test]
fn finer_shapes_follow_the_first() {
    let s = server();
    let publish = |shapes: &Shapes| {
        let mut now = snapshot("one");
        now.machine_3d = Some(shown(1));
        s.publish(now, None, Some(shapes));
    };
    let get = |fine| get(&s, &format!("/{}", model_path(1, fine)));
    let mut shapes = first(b"first");
    publish(&shapes);
    assert!(get(true).0.starts_with("HTTP/1.1 404 "));
    shapes.fine = Some(b"fine"[..].into());
    publish(&shapes);
    assert_eq!(get(false).1, b"first");
    assert_eq!(get(true).1, b"fine");
}

// Reference: IANA media type `model/gltf-binary`. Shapes go out only under the revision that
// the feed names, so that they never stand where others belong.
#[test]
fn the_shapes_go_with_their_revision() {
    let s = server();
    let publish = |revision, file: &[u8]| {
        let mut now = snapshot("one");
        now.machine_3d = Some(shown(revision));
        s.publish(now, None, Some(&first(file)));
    };
    let get = |revision| get(&s, &format!("/{}", model_path(revision, false)));
    publish(1, b"first");
    let (head, body) = get(1);
    assert!(head.contains("Content-Type: model/gltf-binary"), "{head}");
    assert_eq!(body, b"first");
    assert!(get(2).0.starts_with("HTTP/1.1 404 "));
    publish(2, b"second");
    assert_eq!(get(2).1, b"second");
    assert!(get(1).0.starts_with("HTTP/1.1 404 "));
    s.publish(snapshot("none"), None, None);
    assert!(get(2).0.starts_with("HTTP/1.1 404 "));
}

// Reference: gzip (RFC 1952) as `flate2` unpacks it, and RFC 9110 section 8.4 (Content-Encoding),
// 12.5.5 (Vary); RFC 9111 section 5.2.2 and RFC 8246 (what a browser may keep).
#[test]
fn big_files_go_out_small() {
    let mut page = Page::default();
    let text = b"<!DOCTYPE html>".repeat(1000);
    page.add("index.html", text.clone());
    let local = SocketAddr::from((Ipv4Addr::LOCALHOST, 0));
    let s = Server::start(local, page).unwrap_or_else(|e| panic!("{e}"));
    let shapes: Vec<u8> = (0..40_000_u32)
        .flat_map(|i| (i / 7).to_le_bytes())
        .collect();
    let mut now = snapshot("one");
    now.machine_3d = Some(shown(1));
    s.publish(now, None, Some(&first(&shapes)));
    let ask = |method: &str, path: &str, accept: &str| {
        let key = s.key();
        let head = format!("{method} /{key}/{path} HTTP/1.1\r\nHost: 127.0.0.1\r\n");
        ask(&s, &format!("{head}{accept}\r\n"))
    };
    let kept = "Cache-Control: private, max-age=86400, immutable";
    for (path, whole, keep) in [
        ("", &text, "Cache-Control: no-store"),
        (&model_path(1, false), &shapes, kept),
    ] {
        let (head, body) = ask("GET", path, "");
        assert_eq!(&body, whole);
        assert!(!head.contains("Content-Encoding"), "{head}");
        assert!(head.contains("Vary: Accept-Encoding"), "{head}");
        let taken = "Accept-Encoding: gzip, deflate\r\n";
        let (head, body) = ask("GET", path, taken);
        assert!(head.contains("Content-Encoding: gzip"), "{head}");
        assert!(head.contains(&format!("Content-Length: {}", body.len())));
        assert!(head.contains("Vary: Accept-Encoding"), "{head}");
        assert_eq!(head.matches("Cache-Control").count(), 1);
        assert!(head.contains(keep), "{head}");
        assert!(body.len() * 3 < whole.len(), "{}", body.len());
        let mut unpacked = Vec::new();
        flate2::read::GzDecoder::new(&body[..])
            .read_to_end(&mut unpacked)
            .unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(&unpacked, whole);
        // Reference: RFC 9110 section 9.3.2, the same head without the body
        assert_eq!(ask("HEAD", path, taken), (head, Vec::new()));
    }
}

// No outside reference: when the lathe's screen hangs, the feed goes on and says how old
// its news is.
#[test]
fn the_age_grows_while_nothing_is_published() {
    let s = server();
    s.publish(snapshot("one"), None, None);
    let mut e = Events::open(&s);
    let begin = Instant::now();
    let ages: Vec<f64> = (0..3)
        .map(|_| e.next().unwrap_or_else(|| panic!("closed")).age_s)
        .collect();
    assert!(ages[2] >= 1.9 * HEARTBEAT_S, "{ages:?}");
    assert!(ages[2] <= begin.elapsed().as_secs_f64() + 0.5, "{ages:?}");
}

// No outside reference: switching it off ends what is open and frees the port.
#[test]
fn switching_off_ends_every_connection() {
    let s = server();
    s.publish(snapshot("one"), None, None);
    let mut e = Events::open(&s);
    assert!(e.next().is_some());
    assert_eq!(s.viewers(), 1);
    let address = s.address();
    drop(s);
    assert_eq!(e.next(), None);
    assert!(TcpStream::connect(address).is_err());
}

// Reference: RFC 9110 section 15.6.4 (503). Phones that pile up cannot take the lathe's
// computer down.
#[test]
fn one_viewer_too_many_is_turned_away() {
    let s = server();
    s.publish(snapshot("one"), None, None);
    let open: Vec<Events> = (0..MOST_CONNECTIONS).map(|_| Events::open(&s)).collect();
    let (head, _) = get(&s, "/");
    assert!(head.starts_with("HTTP/1.1 503 "), "{head}");
    drop(open);
    // The server notices at the next heartbeat.
    let until = Instant::now() + Duration::from_secs(10);
    while s.viewers() > 0 && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(100));
    }
    assert!(get(&s, "/").0.starts_with("HTTP/1.1 200 "));
}

// No outside reference: a request without an end is dropped, not kept in memory.
#[test]
fn an_endless_request_is_cut_off() {
    let s = server();
    let mut c = send(&s, "GET / HTTP/1.1\r\n");
    let line = format!("X: {}\r\n", "a".repeat(1000));
    let mut dropped = false;
    for _ in 0..1000 {
        if c.write_all(line.as_bytes()).is_err() {
            dropped = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    assert!(dropped);
}

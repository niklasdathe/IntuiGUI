//! Watching the lathe from a phone, from the lathe's screen to the feed (issue #138).

use std::io::{Read, Write};
use std::net::{Ipv4Addr, TcpStream};
use std::path::{Path, PathBuf};
use std::thread::sleep;
use std::time::Duration;

use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use intuigui_app::{IntuiGui, demo, design, phone};
use intuigui_bridge::feed::Update;
use intuigui_bridge::server::local_address;
use intuigui_protocol::{
    Axis, Command, Envelope, MachineState, MachineStatus, OperatingMode, ProgramState,
    SpindleDirection,
};

/// The answer to the bar and the zero, asked before a program runs (issue #221).
const HELD: &str = "It is held like this and the zero is set";

/// A folder with a stand-in for the built page.
fn page_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("intuigui-phone-{}-{name}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("{e}"));
    std::fs::write(dir.join("index.html"), "<!DOCTYPE html>").unwrap_or_else(|e| panic!("{e}"));
    dir
}

/// IntuiGUI on the mock lathe, showing itself on a free port.
fn harness(dir: &Path) -> Harness<'static, IntuiGui> {
    let mut app = demo::demo_app();
    app.phone.set_up(Some(0), Some(dir));
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_context_setup(design::install)
        .with_theme(egui::Theme::Light)
        .with_render_cursor(false)
        .build_ui_state(|ui, app: &mut IntuiGui| app.ui(ui), app);
    h.step();
    h
}

fn press(h: &mut Harness<'static, IntuiGui>, label: &str) {
    h.get_by_label(label).click();
    for _ in 0..3 {
        h.step();
    }
}

/// Port and key.
fn door(h: &Harness<'static, IntuiGui>) -> (u16, String) {
    let server = h.state().phone.server();
    let server = server.unwrap_or_else(|| panic!("off"));
    (server.address().port(), server.key().into())
}

fn send(port: u16, request: &str) -> TcpStream {
    let mut c = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).unwrap_or_else(|e| panic!("{e}"));
    c.set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap_or_else(|e| panic!("{e}"));
    c.write_all(request.as_bytes())
        .unwrap_or_else(|e| panic!("{e}"));
    c
}

/// The first event of a feed opened now.
fn latest((port, key): (u16, String)) -> Update {
    let request = format!("GET /{key}/feed HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n");
    let mut c = send(port, &request);
    let mut all = String::new();
    let mut buffer = [0; 4096];
    loop {
        let n = c.read(&mut buffer).unwrap_or_else(|e| panic!("{e}"));
        assert!(n > 0, "closed: {all}");
        all.push_str(&String::from_utf8_lossy(&buffer[..n]));
        if let Some((_, rest)) = all.split_once("data: ")
            && let Some((event, _)) = rest.split_once("\n\n")
        {
            return Update::parse(event).unwrap_or_else(|e| panic!("{e}"));
        }
    }
}

fn status(h: &Harness<'static, IntuiGui>) -> MachineStatus {
    let s = h.state().machine.status().cloned();
    s.unwrap_or_else(|| panic!("no status"))
}

// Reference: the lathe's own screen (differential): a viewer gets the status that screen
// shows at that moment, value for value.
#[test]
fn a_viewer_sees_what_the_lathe_s_screen_shows() {
    let dir = page_dir("same");
    let mut h = harness(&dir);
    h.state_mut().phone.switch_on();
    for (label, state) in [
        ("Reset emergency stop", MachineState::Off),
        ("Switch on", MachineState::On),
    ] {
        press(&mut h, label);
        sleep(Duration::from_millis(120));
        h.step();
        let seen = latest(door(&h));
        assert_eq!(seen.snapshot.status, Ok(status(&h)), "after {label}");
        assert_eq!(status(&h).state, state);
        assert_eq!(seen.snapshot.notice.as_deref(), Some(demo::notice()));
        assert!(seen.age_s < 1.0);
    }
    let _ = std::fs::remove_dir_all(dir);
}

// Reference: the feed names the file and its groups; the `gltf` crate, another reader of glTF
// 2.0, finds as many of them. The operator never opened the 3D page.
#[test]
fn the_machine_s_shapes_come_with_the_feed() {
    let dir = page_dir("shapes");
    let mut h = harness(&dir);
    h.state_mut().phone.switch_on();
    let begin = std::time::Instant::now();
    let machine = loop {
        h.step();
        if let Some(m) = latest(door(&h)).snapshot.machine_3d {
            break m;
        }
        assert!(begin.elapsed().as_secs() < 60, "no shapes");
        sleep(Duration::from_millis(100));
    };
    assert!(machine.simplified);
    let (port, key) = door(&h);
    let path = intuigui_bridge::feed::model_path(machine.revision, false);
    let request = format!("GET /{key}/{path} HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n");
    let mut all = Vec::new();
    send(port, &request)
        .read_to_end(&mut all)
        .unwrap_or_else(|e| panic!("{e}"));
    let body = all.windows(4).position(|w| w == b"\r\n\r\n");
    let body = &all[body.unwrap_or_else(|| panic!("no head")) + 4..];
    let file = gltf::Gltf::from_slice(body).unwrap_or_else(|e| panic!("{e}"));
    let groups = file.nodes().find(|n| n.name() == Some("machine"));
    let groups = groups.unwrap_or_else(|| panic!("no machine"));
    assert_eq!(groups.children().count(), machine.moves.len());
    let _ = std::fs::remove_dir_all(dir);
}

// Reference: RFC 9110 section 9.2.1 (safe methods do not change the server's state) and
// the mock lathe's own status as the witness: whatever a phone sends, in the protocol's
// own words or as a query, the machine stays as it is.
#[test]
fn nothing_a_viewer_sends_reaches_the_machine() {
    let dir = page_dir("nothing");
    let mut h = harness(&dir);
    h.state_mut().phone.switch_on();
    press(&mut h, "Reset emergency stop");
    press(&mut h, "Switch on");
    let before = status(&h);
    let (port, key) = door(&h);
    let commands = [
        Command::EmergencyStop,
        Command::PowerOff,
        Command::HomeAll,
        Command::SetMode(OperatingMode::Automatic),
        Command::ManualDataInput("G0 X50".into()),
        Command::JogIncrement {
            axis: Axis::Z,
            velocity: 5.0,
            distance: 1.0,
        },
        Command::Run { from_line: None },
        Command::Spindle {
            spindle: 0,
            direction: SpindleDirection::Clockwise,
        },
        Command::SetFeedOverride(10.0),
    ];
    for (id, command) in (0..).zip(commands) {
        let body = serde_json::to_string(&Envelope::Command { id, command })
            .unwrap_or_else(|e| panic!("{e}"));
        let query: String = body.bytes().map(|b| format!("%{b:02X}")).collect();
        let n = body.len();
        for request in [
            format!(
                "POST /{key}/feed HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Length: {n}\r\n\r\n{body}"
            ),
            format!(
                "PUT /{key}/command HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Length: {n}\r\n\r\n{body}"
            ),
            format!("GET /{key}/program?command={query} HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n"),
            format!("GET /{key}/feed HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n{body}\n"),
            format!("{body}\r\n\r\n"),
        ] {
            let mut c = send(port, &request);
            let mut some = [0; 64];
            let _ = c.read(&mut some);
        }
    }
    sleep(Duration::from_millis(200));
    h.step();
    assert_eq!(status(&h), before);
    assert!(h.state().machine.log().entries().is_empty());
    let _ = std::fs::remove_dir_all(dir);
}

// Reference: ISO/IEC 18004 (QR code), read back from the picture of the screen by a second
// implementation (rqrr), which knows nothing of the one that draws it.
#[test]
fn the_code_on_the_screen_opens_the_page() {
    let dir = page_dir("code");
    let mut h = harness(&dir);
    press(&mut h, "Settings of this screen");
    press(&mut h, phone::label());
    press(&mut h, "Show on phones");
    let Some(ip) = local_address() else {
        h.get_by_label("This computer is in no network, so no phone can reach it.");
        return;
    };
    let (port, key) = door(&h);
    let link = phone::link(ip, port, &key);
    h.get_by_label(link.as_str());
    let img = h.render().unwrap_or_else(|e| panic!("render: {e}"));
    let grey = image::DynamicImage::ImageRgba8(img).to_luma8();
    let (w, hgt) = (grey.width() as usize, grey.height() as usize);
    let mut read = rqrr::PreparedImage::prepare_from_greyscale(w, hgt, |x, y| {
        grey.get_pixel(x as u32, y as u32).0[0]
    });
    let grids = read.detect_grids();
    assert_eq!(grids.len(), 1);
    let (_, content) = grids[0].decode().unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(content, link);

    // It is off when the operator says so.
    press(&mut h, "Stop showing");
    assert!(h.state().phone.server().is_none());
    // The next time it is another code: who could watch before cannot any more.
    press(&mut h, "Show on phones");
    assert_ne!(door(&h).1, key);
    let _ = std::fs::remove_dir_all(dir);
}

// Reference: ISO 13850 (the stop stays available; clause unverified): the open panel locks
// nothing and covers neither the machine's state nor a button that stops something.
#[test]
fn the_panel_leaves_the_stop_buttons_free() {
    let dir = page_dir("free");
    let mut h = harness(&dir);
    press(&mut h, "Reset emergency stop");
    press(&mut h, "Switch on");
    press(&mut h, "Home all axes");
    sleep(Duration::from_millis(500));
    h.step();
    press(&mut h, "Program");
    press(&mut h, "shaft.ngc");
    press(&mut h, HELD);
    press(&mut h, "Settings of this screen");
    press(&mut h, phone::label());
    press(&mut h, "Show on phones");
    press(&mut h, "Program");
    press(&mut h, "Run program");
    assert_eq!(status(&h).program_state, ProgramState::Running);
    if std::env::var_os("INTUIGUI_SCREENSHOTS").is_some() {
        let img = h.render().unwrap_or_else(|e| panic!("render: {e}"));
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/images");
        img.save(dir.join("viewer-switch.png"))
            .unwrap_or_else(|e| panic!("save: {e}"));
    }
    press(&mut h, "Pause");
    assert_eq!(status(&h).program_state, ProgramState::Paused);
    press(&mut h, "Stop program");
    assert_eq!(status(&h).program_state, ProgramState::Idle);
    press(&mut h, "Machine");
    press(&mut h, "Switch off");
    assert_eq!(status(&h).state, MachineState::Off);
    let _ = std::fs::remove_dir_all(dir);
}

// No outside reference: a port in use or a missing page is said on the screen.
#[test]
fn what_is_in_the_way_is_said() {
    let dir = page_dir("way");
    let mut h = harness(&dir);
    let taken = std::net::TcpListener::bind((Ipv4Addr::UNSPECIFIED, 0));
    let taken = taken.unwrap_or_else(|e| panic!("{e}"));
    let port = taken.local_addr().unwrap_or_else(|e| panic!("{e}")).port();
    let phone = &mut h.state_mut().phone;
    phone.set_up(Some(port), None);
    phone.switch_on();
    let why = phone.problem().unwrap_or_default().to_string();
    assert!(why.contains(&format!("port {port} is in use")), "{why}");
    phone.set_up(None, Some(Path::new("/nowhere")));
    phone.switch_on();
    let why = phone.problem().unwrap_or_default().to_string();
    assert!(why.contains("not installed"), "{why}");
    let _ = std::fs::remove_dir_all(dir);
}

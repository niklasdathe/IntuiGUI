//! LinuxCNC's control ports seen from another computer (issue #78).
//!
//! Reference: a second network host, made with a Linux network namespace and a virtual
//! cable (ip-netns(8), veth(4)), that opens plain TCP connections with Python's `socket`.
//! What it can reach is the truth; the backend's warning must agree before and after
//! `packaging/firewall/intuigui.nft` is loaded, and IntuiGUI must keep working on 127.0.0.1.
//!
//! Needs `LINUXCNC_DIR` and `LINUXCNC_LATHE_SIM_DIR`, and `INTUIGUI_NETWORK_TEST=1` because
//! it changes this machine's network with `sudo` (its own namespace, cable and firewall
//! table, removed at the end); skips without them.

mod common;

use std::process::Command as Proc;
use std::time::{Duration, Instant};

use common::{env_dirs, start_sim_with};
use intuigui_backend_linuxcnc::rsh::{Rsh, RshConfig, RshError};
use intuigui_backend_linuxcnc::{LinuxCnc, LinuxCncConfig, exposure};
use intuigui_controller::Controller;
use intuigui_protocol::{Command, Event, MachineState};

const PEER: &str = "intuigui-peer";
/// Addresses from RFC 5737's TEST-NET-2, never used on a real network.
const HERE: &str = "198.51.100.1";
const RULE: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../packaging/firewall/intuigui.nft"
);

fn root(line: &str) -> bool {
    Proc::new("sudo")
        .arg("-n")
        .args(line.split(' '))
        .status()
        .is_ok_and(|s| s.success())
}

/// The second computer; taken away, with the firewall table, on drop.
struct Peer;

impl Peer {
    fn new() -> Peer {
        let peer = Peer;
        for line in [
            format!("ip netns add {PEER}"),
            format!("ip link add intuigui0 type veth peer name eth0 netns {PEER}"),
            format!("ip addr add {HERE}/24 dev intuigui0"),
            "ip link set intuigui0 up".into(),
            format!("ip netns exec {PEER} ip addr add 198.51.100.2/24 dev eth0"),
            format!("ip netns exec {PEER} ip link set eth0 up"),
        ] {
            assert!(root(&line), "failed: {line}");
        }
        peer
    }

    /// Whether the second computer can open a connection to `port` here.
    fn reaches(&self, port: u16) -> bool {
        let out = Proc::new("sudo")
            .args(["-n", "ip", "netns", "exec", PEER, "python3", "-c"])
            .arg(format!(
                "import socket\n\
                 try: socket.create_connection(('{HERE}', {port}), 3); print('open')\n\
                 except OSError: print('closed')"
            ))
            .output()
            .unwrap_or_else(|e| panic!("{e}"));
        match String::from_utf8_lossy(&out.stdout).trim() {
            "open" => true,
            "closed" => false,
            _ => panic!("peer: {}", String::from_utf8_lossy(&out.stderr)),
        }
    }
}

impl Drop for Peer {
    fn drop(&mut self) {
        root("nft delete table inet intuigui");
        root("ip link delete intuigui0");
        root(&format!("ip netns delete {PEER}"));
    }
}

/// The ports the backend finds open at the address the peer uses.
fn found_open() -> Vec<u16> {
    exposure::open_ports(&[5005, 5007])
        .iter()
        .filter(|a| a.ip().to_string() == HERE)
        .map(|a| a.port())
        .collect()
}

#[test]
fn only_this_machine_reaches_the_control_ports_with_the_rule() {
    let (Some((lcnc, sim)), Some(_)) = (env_dirs(), std::env::var_os("INTUIGUI_NETWORK_TEST"))
    else {
        eprintln!("skipped: set LINUXCNC_DIR, LINUXCNC_LATHE_SIM_DIR and INTUIGUI_NETWORK_TEST");
        return;
    };
    let work = std::env::temp_dir().join("intuigui-network");
    let _sim = start_sim_with(
        &lcnc,
        &sim,
        &work,
        "linuxcncrsh --connectpw Turn1 --enablepw=Turn2",
    );
    let peer = Peer::new();

    // Own passwords: LinuxCNC refuses the published ones, IntuiGUI reads the INI file's.
    assert!(matches!(
        Rsh::connect(&RshConfig::default()),
        Err(RshError::Nak(_) | RshError::Io(_))
    ));
    let ini = std::fs::read_to_string(work.join("m.ini")).unwrap_or_default();
    let rsh = RshConfig::from_ini(&ini).unwrap_or_else(|e| panic!("{e}"));
    let mut c = LinuxCnc::connect(&LinuxCncConfig {
        rsh,
        linuxcnc_bin: Some(lcnc.join("bin")),
        ..LinuxCncConfig::default()
    })
    .unwrap_or_else(|e| panic!("connect: {e}"));

    // As LinuxCNC comes: both ports are open to the other computer, and the backend warns.
    assert!(peer.reaches(5005) && peer.reaches(5007));
    assert_eq!(found_open(), [5005, 5007]);
    let t0 = Instant::now();
    while c.warnings().is_empty() {
        assert!(t0.elapsed() < Duration::from_secs(10), "no warning");
        std::thread::sleep(Duration::from_millis(50));
    }
    eprintln!("warning: {}", c.warnings()[0]);

    // With the rule (loaded twice: loading again must not fail or double it).
    for _ in 0..2 {
        assert!(root(&format!("nft -f {RULE}")), "nft refused the rule");
    }
    assert!(!peer.reaches(5005) && !peer.reaches(5007));
    assert_eq!(exposure::open_ports(&[5005, 5007]), []);

    // IntuiGUI still works: a new session, a command, and the look at the message queue
    // on port 5005 (issue #71), whose failure would arrive as a message.
    drop(c);
    let mut c = LinuxCnc::connect(&LinuxCncConfig {
        rsh: RshConfig::from_ini(&ini).unwrap_or_else(|e| panic!("{e}")),
        linuxcnc_bin: Some(lcnc.join("bin")),
        ..LinuxCncConfig::default()
    })
    .unwrap_or_else(|e| panic!("connect behind the rule: {e}"));
    c.command(&Command::ResetEmergencyStop)
        .unwrap_or_else(|e| panic!("{e}"));
    let t0 = Instant::now();
    while c.status().map(|s| s.state) != Ok(MachineState::Off) {
        assert!(t0.elapsed() < Duration::from_secs(10), "reset not seen");
        std::thread::sleep(Duration::from_millis(50));
    }
    assert_eq!(c.events(), Ok(Vec::<Event>::new()));
    assert!(c.warnings().is_empty());

    // And the other way round: without the rule the ports are open again.
    assert!(root("nft delete table inet intuigui"));
    assert!(peer.reaches(5005) && peer.reaches(5007));
    assert_eq!(found_open(), [5005, 5007]);
}

//! Whether other computers may reach LinuxCNC's control ports (issue #78).
//!
//! `linuxcncsvr` (5005, no password) and `linuxcncrsh` (5007) listen on every network
//! interface (observed, `docs/bridge/linuxcnc-observed.md`). IntuiGUI itself uses
//! 127.0.0.1 only, so nothing needs them on the network. This module connects to the ports
//! through the machine's own network addresses and closes the connection again, sending
//! nothing. IntuiGUI's firewall rule (`packaging/firewall/intuigui.nft`) refuses exactly
//! that, so a refused connection shows the rule is loaded, without administrator rights.
//!
//! A different firewall that filters by network interface only is not seen this way: the
//! ports then still answer here, and the warning says "may".
//!
//! The addresses come from Linux: `/proc/net/fib_trie` (IPv4, `/32 host LOCAL` entries)
//! and `/proc/net/if_inet6` (IPv6), see `proc(5)`.

use intuigui_words::tr;
use std::collections::BTreeSet;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, SocketAddrV6, TcpStream};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

/// Longest wait per port; a firewall that drops instead of refusing uses all of it.
const TIMEOUT: Duration = Duration::from_millis(300);
/// How often the ports are tried again: a cable or Wi-Fi may be connected later.
const EVERY: Duration = Duration::from_secs(30);

/// The local IPv4 addresses in `/proc/net/fib_trie`, loopback left out.
fn ipv4_addresses(fib_trie: &str) -> BTreeSet<Ipv4Addr> {
    let mut out = BTreeSet::new();
    let mut leaf = None;
    for line in fib_trie.lines().map(str::trim) {
        if let Some(a) = line.strip_prefix("|-- ") {
            leaf = a.parse::<Ipv4Addr>().ok();
        } else if line == "/32 host LOCAL" {
            out.extend(leaf.filter(|a| !a.is_loopback()));
        }
    }
    out
}

/// The IPv6 addresses in `/proc/net/if_inet6` with their interface numbers (needed to
/// connect to link-local ones), loopback left out.
fn ipv6_addresses(if_inet6: &str) -> BTreeSet<(Ipv6Addr, u32)> {
    if_inet6
        .lines()
        .filter_map(|line| {
            let mut words = line.split_whitespace();
            let address = Ipv6Addr::from(u128::from_str_radix(words.next()?, 16).ok()?);
            let interface = u32::from_str_radix(words.next()?, 16).ok()?;
            (!address.is_loopback()).then_some((address, interface))
        })
        .collect()
}

/// This machine's network addresses.
fn own_addresses() -> Vec<SocketAddr> {
    let read = |path| std::fs::read_to_string(path).unwrap_or_default();
    let v4 = ipv4_addresses(&read("/proc/net/fib_trie"))
        .into_iter()
        .map(|a| SocketAddr::new(IpAddr::V4(a), 0));
    let v6 = ipv6_addresses(&read("/proc/net/if_inet6"))
        .into_iter()
        .map(|(a, interface)| SocketAddr::V6(SocketAddrV6::new(a, 0, 0, interface)));
    v4.chain(v6).collect()
}

/// The network addresses of this machine at which one of `ports` answers.
pub fn open_ports(ports: &[u16]) -> Vec<SocketAddr> {
    let mut out = Vec::new();
    for mut address in own_addresses() {
        for port in ports {
            address.set_port(*port);
            if TcpStream::connect_timeout(&address, TIMEOUT).is_ok() {
                out.push(address);
            }
        }
    }
    out
}

/// What the operator reads when ports answer; `None` when none does.
pub fn warning(open: &[SocketAddr]) -> Option<String> {
    if open.is_empty() {
        return None;
    }
    let ports: BTreeSet<u16> = open.iter().map(SocketAddr::port).collect();
    let list = |v: Vec<String>| v.join(", ");
    Some(tr!(
        "Other computers on the network may be able to control this machine \
         (open ports: {}). Load IntuiGUI's firewall rule to close them.",
        list(ports.iter().map(u16::to_string).collect()),
    ))
}

/// Tries the ports now and then on its own thread, so that a firewall that lets the
/// attempts time out never holds up the screen.
pub struct Watch {
    open: Arc<Mutex<Vec<SocketAddr>>>,
    /// Dropped with the watch, which ends the thread.
    _stop: Sender<()>,
}

impl Watch {
    /// Start watching `ports`.
    pub fn start(ports: Vec<u16>) -> Watch {
        let open = Arc::new(Mutex::new(Vec::new()));
        let (stop, stopped) = mpsc::channel::<()>();
        let result = Arc::clone(&open);
        std::thread::spawn(move || {
            loop {
                let found = open_ports(&ports);
                *result.lock().unwrap_or_else(PoisonError::into_inner) = found;
                if stopped.recv_timeout(EVERY) != Err(RecvTimeoutError::Timeout) {
                    break;
                }
            }
        });
        Watch { open, _stop: stop }
    }

    /// The addresses that answered at the last try.
    pub fn open(&self) -> Vec<SocketAddr> {
        self.open
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Reference: `/proc/net/fib_trie` of a Linux 6 machine whose only address besides
    // loopback is 192.0.2.2/24 according to `ip -4 addr` (iproute2).
    #[test]
    fn ipv4_addresses_equal_ip_addr() {
        let text = "\
Local:
  +-- 0.0.0.0/0 3 0 5
     |-- 0.0.0.0
        /0 universe UNICAST
     +-- 127.0.0.0/8 2 0 2
        +-- 127.0.0.0/31 1 0 0
           |-- 127.0.0.0
              /8 host LOCAL
           |-- 127.0.0.1
              /32 host LOCAL
        |-- 127.255.255.255
           /32 link BROADCAST
     +-- 192.0.2.0/24 2 0 2
        +-- 192.0.2.0/30 2 0 2
           |-- 192.0.2.0
              /24 link UNICAST
           |-- 192.0.2.2
              /32 host LOCAL
        |-- 192.0.2.255
           /32 link BROADCAST
";
        assert_eq!(
            ipv4_addresses(text).into_iter().collect::<Vec<_>>(),
            [Ipv4Addr::new(192, 0, 2, 2)]
        );
    }

    // Reference: the `/proc/net/if_inet6` format in The Linux Documentation Project's
    // "Linux IPv6 HOWTO", section "if_inet6" (address, interface number in hexadecimal, …).
    #[test]
    fn ipv6_addresses_follow_the_documented_format() {
        let text = "\
00000000000000000000000000000001 01 80 10 80       lo
fe80000000000000021122fffe334455 0a 40 20 80     eth0
";
        let want: Ipv6Addr = "fe80::211:22ff:fe33:4455"
            .parse()
            .unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(
            ipv6_addresses(text).into_iter().collect::<Vec<_>>(),
            [(want, 10)]
        );
    }

    // No outside reference: regression test of the wording.
    #[test]
    fn the_warning_names_each_port_once() {
        assert_eq!(warning(&[]), None);
        let open = ["192.0.2.2:5005", "192.0.2.2:5007", "198.51.100.7:5007"]
            .map(|a| a.parse().unwrap_or_else(|e| panic!("{e}")));
        assert!(warning(&open).is_some_and(|w| w.contains("(open ports: 5005, 5007)")));
    }
}

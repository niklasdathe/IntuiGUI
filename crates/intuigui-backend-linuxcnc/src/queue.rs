//! What waits in LinuxCNC's operator message queue, looked at without taking it.
//!
//! `linuxcncrsh`'s `get error`, `get operator_display` and `get operator_text` each take
//! one entry of any kind and lose it when it is not the kind asked for (issues #66, #71).
//! Knowing the kind of the next entry before asking avoids that. LinuxCNC's message server
//! answers this on TCP port 5005; its answer carries the kind but not the text, so the
//! text still comes from `linuxcncrsh`.
//!
//! Written from observing the running server only (`docs/bridge/linuxcnc-observed.md`,
//! "Looking at the queue"). This client sends two requests, "name of buffer 3" and "show
//! the next entry of buffer 3", and never writes to or takes from a buffer.

use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::time::Duration;

/// Request numbers and the queue's buffer number, as observed.
const REQUEST_READ: u32 = 1;
const REQUEST_NAME: u32 = 12;
const ACCESS_LOOK: u32 = 3;
const ERROR_BUFFER: u32 = 3;
/// The name the server gives for the operator message queue.
const ERROR_BUFFER_NAME: &[u8] = b"emcError";

/// Longest wait for an answer (observed: under 3 ms on the same machine).
const TIMEOUT: Duration = Duration::from_millis(500);
/// Largest entry accepted; observed entries have 12 bytes.
const MAX_ENTRY: usize = 8192;

/// The kind of a queue entry, by the `linuxcncrsh` request that answers with it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// `get error`.
    Error,
    /// `get operator_text`.
    Text,
    /// `get operator_display`.
    Display,
}

impl Kind {
    /// From the message number: `NML_ERROR` 1, `NML_TEXT` 2, `NML_DISPLAY` 3,
    /// `OPERATOR_ERROR` 11, `OPERATOR_TEXT` 12, `OPERATOR_DISPLAY` 13 (constants of
    /// LinuxCNC's Python interface). An unknown number is read as an error.
    fn from_number(n: u32) -> Kind {
        match n {
            2 | 12 => Kind::Text,
            3 | 13 => Kind::Display,
            _ => Kind::Error,
        }
    }
}

/// An open connection to LinuxCNC's message server.
pub struct Queue {
    stream: TcpStream,
    serial: u32,
}

impl Queue {
    /// Connect and check that buffer 3 is the operator message queue.
    pub fn connect(address: &str) -> Result<Queue, String> {
        let addr = address
            .to_socket_addrs()
            .map_err(|e| format!("{address}: {e}"))?
            .next()
            .ok_or_else(|| format!("no address for {address}"))?;
        let io = |e: std::io::Error| format!("{address}: {e}");
        let stream = TcpStream::connect_timeout(&addr, TIMEOUT).map_err(io)?;
        stream.set_read_timeout(Some(TIMEOUT)).map_err(io)?;
        stream.set_write_timeout(Some(TIMEOUT)).map_err(io)?;
        stream.set_nodelay(true).map_err(io)?;
        let mut q = Queue { stream, serial: 0 };
        q.send(REQUEST_NAME, 0)?;
        // Serial number, status, then the name padded with zeros to 32 bytes.
        let mut reply = [0u8; 40];
        q.receive(&mut reply)?;
        q.check_serial(&reply)?;
        let name = reply[8..].split(|b| *b == 0).next().unwrap_or_default();
        if name != ERROR_BUFFER_NAME {
            return Err(format!(
                "{address}: buffer {ERROR_BUFFER} is {:?}, not the message queue",
                String::from_utf8_lossy(name)
            ));
        }
        Ok(q)
    }

    /// The kind of the next entry, left in the queue; `None` when the queue is empty.
    /// After an error the connection is out of step and must be dropped.
    pub fn next_kind(&mut self) -> Result<Option<Kind>, String> {
        self.send(REQUEST_READ, ACCESS_LOOK)?;
        // Serial number, status, entry size, entry number, already read.
        let mut head = [0u8; 20];
        self.receive(&mut head)?;
        self.check_serial(&head)?;
        let size = word(&head, 2) as usize;
        if size == 0 {
            return Ok(None);
        }
        if !(4..=MAX_ENTRY).contains(&size) {
            return Err(format!("message queue: entry of {size} bytes"));
        }
        let mut entry = vec![0u8; size];
        self.receive(&mut entry)?;
        Ok(Some(Kind::from_number(word(&entry, 0))))
    }

    /// Five big-endian words: serial number, request, buffer, access, last entry seen
    /// (always 0: a queue answers with its next entry whatever is given here).
    fn send(&mut self, request: u32, access: u32) -> Result<(), String> {
        let mut bytes = Vec::with_capacity(20);
        for w in [self.serial, request, ERROR_BUFFER, access, 0] {
            bytes.extend_from_slice(&w.to_be_bytes());
        }
        self.serial = self.serial.wrapping_add(1);
        self.stream
            .write_all(&bytes)
            .map_err(|e| format!("message queue: {e}"))
    }

    fn receive(&mut self, buffer: &mut [u8]) -> Result<(), String> {
        self.stream
            .read_exact(buffer)
            .map_err(|e| format!("message queue: {e}"))
    }

    /// An answer carries the request's serial number plus one.
    fn check_serial(&self, reply: &[u8]) -> Result<(), String> {
        let got = word(reply, 0);
        if got == self.serial {
            Ok(())
        } else {
            Err(format!(
                "message queue: answer {got}, expected {}",
                self.serial
            ))
        }
    }
}

fn word(bytes: &[u8], index: usize) -> u32 {
    let mut w = [0u8; 4];
    w.copy_from_slice(&bytes[index * 4..index * 4 + 4]);
    u32::from_be_bytes(w)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    /// A server that answers each 20-byte request with the next recorded answer and
    /// returns the requests it got.
    fn replay(answers: Vec<Vec<u8>>) -> (String, std::thread::JoinHandle<Vec<Vec<u8>>>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap_or_else(|e| panic!("{e}"));
        let address = listener
            .local_addr()
            .unwrap_or_else(|e| panic!("{e}"))
            .to_string();
        let server = std::thread::spawn(move || {
            let (mut s, _) = listener.accept().unwrap_or_else(|e| panic!("{e}"));
            let mut requests = Vec::new();
            for a in answers {
                let mut r = vec![0u8; 20];
                s.read_exact(&mut r).unwrap_or_else(|e| panic!("{e}"));
                requests.push(r);
                s.write_all(&a).unwrap_or_else(|e| panic!("{e}"));
            }
            requests
        });
        (address, server)
    }

    fn words(w: &[u32]) -> Vec<u8> {
        w.iter().flat_map(|w| w.to_be_bytes()).collect()
    }

    fn name_answer(name: &[u8]) -> Vec<u8> {
        let mut a = words(&[1, 0]);
        a.extend_from_slice(name);
        a.resize(40, 0);
        a
    }

    // Reference: bytes recorded from LinuxCNC 2.10 (f6d2c4e) on the ModuLathe v2 with a
    // `(MSG, …)`, then a refused move, in the queue (docs/bridge/linuxcnc-observed.md,
    // "Looking at the queue"); kinds as `linuxcnc.error_channel` numbers them.
    #[test]
    fn recorded_answers_give_the_kinds() {
        let (address, server) = replay(vec![
            name_answer(b"emcError"),
            words(&[2, 2, 12, 13, 0, 13, 0, 280]),
            words(&[3, 2, 12, 14, 0, 11, 0, 280]),
            words(&[4, 1, 0, 0, 1]),
        ]);
        let mut q = Queue::connect(&address).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(q.next_kind(), Ok(Some(Kind::Display)));
        assert_eq!(q.next_kind(), Ok(Some(Kind::Error)));
        assert_eq!(q.next_kind(), Ok(None));
        let requests = server.join().unwrap_or_else(|e| panic!("{e:?}"));
        assert_eq!(requests[0], words(&[0, 12, 3, 0, 0]));
        assert_eq!(requests[1], words(&[1, 1, 3, 3, 0]));
    }

    // No outside reference: regression test that a different buffer layout is refused.
    #[test]
    fn another_buffer_is_refused() {
        let (address, _server) = replay(vec![name_answer(b"emcStatus")]);
        assert!(Queue::connect(&address).is_err_and(|e| e.contains("emcStatus")));
    }
}

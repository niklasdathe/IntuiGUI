//! A client of LinuxCNC's `linuxcncrsh` text protocol (`linuxcncrsh(1)`), written from
//! its documentation and from observing it (`docs/bridge/linuxcnc-observed.md`).
//!
//! Requests end with `\r\n`; replies end with `\r\n` (documented). The session switches
//! echo off and verbose on, so every `set` answers `ACK` or `NAK` and every `get` answers
//! one line; a failure is preceded by an `error: <reason>` line (observed).

use intuigui_words::tr;
use std::io::{BufRead, BufReader, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::time::Duration;

use crate::parse;

/// Why a request failed.
#[derive(Debug, Clone, PartialEq)]
pub enum RshError {
    /// The connection failed or closed.
    Io(String),
    /// LinuxCNC answered `NAK`, with its `error:` reason if it gave one.
    Nak(String),
    /// A reply that does not have the documented or observed form.
    Unexpected(String),
    /// LinuxCNC is older than 2.10.
    TooOld,
}

impl core::fmt::Display for RshError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            RshError::Io(e) => write!(f, "linuxcncrsh connection: {e}"),
            RshError::Nak(e) => write!(f, "{e}"),
            RshError::Unexpected(e) => write!(f, "unexpected linuxcncrsh reply: {e}"),
            RshError::TooOld => f.write_str(tr!(
                "this LinuxCNC is older than 2.10. IntuiGUI works only with LinuxCNC 2.10. \
                 Its README says how to install that version"
            )),
        }
    }
}

impl std::error::Error for RshError {}

/// Connection settings. Defaults are the documented ones (`linuxcncrsh(1)`): port 5007,
/// connect password `EMC`, enable password `EMCTOO`.
#[derive(Debug, Clone)]
pub struct RshConfig {
    /// Host and port.
    pub address: String,
    /// Connect password (`--connectpw`).
    pub connect_password: String,
    /// Enable password (`--enablepw`); `None` for a read-only session.
    pub enable_password: Option<String>,
    /// Name this client gives in `hello`.
    pub client_name: String,
    /// Longest wait for one reply.
    pub timeout: Duration,
}

impl RshConfig {
    /// The defaults, with the port and passwords LinuxCNC's INI file starts `linuxcncrsh`
    /// with (`[DISPLAY] DISPLAY = linuxcncrsh --connectpw … --enablepw …`), so that they
    /// are written down in one place only.
    pub fn from_ini(ini: &str) -> Result<RshConfig, String> {
        let mut config = RshConfig::default();
        let options = parse::display_options(ini, "linuxcncrsh")
            .ok_or("[DISPLAY] DISPLAY does not start linuxcncrsh")?;
        for (option, value) in options {
            match option {
                parse::RshOption::Port => {
                    let port: u16 = value
                        .parse()
                        .map_err(|_| format!("linuxcncrsh port {value:?}"))?;
                    config.address = format!("127.0.0.1:{port}");
                }
                parse::RshOption::ConnectPassword => config.connect_password = value,
                parse::RshOption::EnablePassword => config.enable_password = Some(value),
            }
        }
        Ok(config)
    }
}

impl Default for RshConfig {
    fn default() -> Self {
        RshConfig {
            address: "127.0.0.1:5007".into(),
            connect_password: "EMC".into(),
            enable_password: Some("EMCTOO".into()),
            client_name: "intuigui".into(),
            timeout: Duration::from_secs(5),
        }
    }
}

/// An open `linuxcncrsh` session.
pub struct Rsh {
    reader: BufReader<TcpStream>,
    writer: TcpStream,
}

impl Rsh {
    /// Connect, say hello, switch echo off and verbose on, take control if an enable
    /// password is given, and use `wait_mode received` (with `done`, `set run` blocks
    /// until the program ends and `set pause` is refused, as observed).
    pub fn connect(config: &RshConfig) -> Result<Rsh, RshError> {
        let addr = config
            .address
            .to_socket_addrs()
            .map_err(|e| RshError::Io(e.to_string()))?
            .next()
            .ok_or_else(|| RshError::Io(format!("no address for {}", config.address)))?;
        let stream = TcpStream::connect_timeout(&addr, config.timeout)
            .map_err(|e| RshError::Io(e.to_string()))?;
        stream
            .set_read_timeout(Some(config.timeout))
            .map_err(|e| RshError::Io(e.to_string()))?;
        stream
            .set_nodelay(true)
            .map_err(|e| RshError::Io(e.to_string()))?;
        let writer = stream
            .try_clone()
            .map_err(|e| RshError::Io(e.to_string()))?;
        let mut rsh = Rsh {
            reader: BufReader::new(stream),
            writer,
        };

        rsh.send(&format!(
            "hello {} {} 1.1",
            config.connect_password, config.client_name
        ))?;
        let hello = rsh.read_line()?;
        if !hello.starts_with("HELLO ACK") {
            return Err(RshError::Nak(format!("hello refused: {hello}")));
        }
        // Echo is on by default; the echo of `set echo off` itself still arrives.
        rsh.send("set echo off")?;
        let _echo = rsh.read_line()?;
        rsh.send("set verbose on")?;
        let mut answer = String::new();
        rsh.reader
            .read_line(&mut answer)
            .map_err(|e| RshError::Io(e.to_string()))?;
        // LinuxCNC 2.9 ends this line with `\n\r` (observed). It must not be asked further:
        // its `linuxcncrsh` crashes at `get spindle_override`, which ends LinuxCNC.
        if answer.ends_with('\n') && !answer.ends_with("\r\n") {
            return Err(RshError::TooOld);
        }
        if !parse::is_ack(answer.trim_end()) {
            return Err(RshError::Unexpected(answer.trim_end().to_string()));
        }
        if let Some(pw) = &config.enable_password {
            rsh.set(&format!("enable {pw}"))?;
            rsh.set("wait_mode received")?;
        }
        Ok(rsh)
    }

    fn send(&mut self, line: &str) -> Result<(), RshError> {
        self.writer
            .write_all(format!("{line}\r\n").as_bytes())
            .map_err(|e| RshError::Io(e.to_string()))
    }

    fn read_line(&mut self) -> Result<String, RshError> {
        let mut line = String::new();
        let n = self
            .reader
            .read_line(&mut line)
            .map_err(|e| RshError::Io(e.to_string()))?;
        if n == 0 {
            return Err(RshError::Io("connection closed".into()));
        }
        Ok(line.trim_end_matches(['\r', '\n']).to_string())
    }

    /// Longest wait for one reply from now on; `None` waits for ever.
    pub fn set_timeout(&self, timeout: Option<Duration>) -> Result<(), RshError> {
        self.reader
            .get_ref()
            .set_read_timeout(timeout)
            .map_err(|e| RshError::Io(e.to_string()))
    }

    /// Read a reply, turning `error: …` + `NAK` into an error. `warning: …` lines that
    /// come before a reply (observed for `set resume`) are skipped.
    fn reply(&mut self) -> Result<String, RshError> {
        let mut line = self.read_line()?;
        while line.starts_with("warning:") {
            line = self.read_line()?;
        }
        if let Some(reason) = parse::error_line(&line) {
            let reason = reason.to_string();
            let _nak = self.read_line()?;
            return Err(RshError::Nak(reason));
        }
        if parse::is_nak(&line) {
            return Err(RshError::Nak(line));
        }
        Ok(line)
    }

    /// `get <subcommand>`: the reply line.
    pub fn get(&mut self, subcommand: &str) -> Result<String, RshError> {
        self.send(&format!("get {subcommand}"))?;
        self.reply()
    }

    /// `get <subcommand>` and its values after the reply name.
    pub fn get_values(&mut self, subcommand: &str) -> Result<Vec<String>, RshError> {
        let line = self.get(subcommand)?;
        let name = subcommand.split_whitespace().next().unwrap_or(subcommand);
        parse::reply_values(&line, name)
            .map(|v| v.into_iter().map(str::to_string).collect())
            .ok_or(RshError::Unexpected(line))
    }

    /// `get <subcommand>` and the text after the reply name.
    pub fn get_text(&mut self, subcommand: &str) -> Result<String, RshError> {
        let line = self.get(subcommand)?;
        let name = subcommand.split_whitespace().next().unwrap_or(subcommand);
        parse::reply_text(&line, name)
            .map(str::to_string)
            .ok_or(RshError::Unexpected(line))
    }

    /// `set <subcommand>`: `Ok` on `ACK`.
    pub fn set(&mut self, subcommand: &str) -> Result<(), RshError> {
        self.send(&format!("set {subcommand}"))?;
        let line = self.reply()?;
        if parse::is_ack(&line) {
            Ok(())
        } else {
            Err(RshError::Unexpected(line))
        }
    }

    /// `shutdown`: ask LinuxCNC to shut down (documented: only when the session has
    /// control, and LinuxCNC exits only if `linuxcncrsh` is its `DISPLAY`).
    pub fn shutdown(&mut self) -> Result<(), RshError> {
        self.send("shutdown")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Reference: the answers of Debian 12's LinuxCNC 2.9.0~pre1 and of LinuxCNC 2.10 (commit
    // f6d2c4e), recorded in docs/bridge/linuxcnc-observed.md.
    #[test]
    fn linuxcnc_2_9_is_refused_before_anything_else_is_asked() {
        let session = |verbose: &'static str| {
            let server =
                std::net::TcpListener::bind("127.0.0.1:0").unwrap_or_else(|e| panic!("{e}"));
            let address = server
                .local_addr()
                .map(|a| a.to_string())
                .unwrap_or_default();
            let asked = std::thread::spawn(move || {
                let (mut s, _) = server.accept().unwrap_or_else(|e| panic!("{e}"));
                let mut asked = Vec::new();
                let lines = BufReader::new(s.try_clone().unwrap_or_else(|e| panic!("{e}"))).lines();
                for line in lines.map_while(Result::ok) {
                    let answer = match line.trim_end() {
                        "set echo off" => "set echo off\r\n",
                        "set verbose on" => verbose,
                        l if l.starts_with("hello") => "HELLO ACK EMCNETSVR 1.1\r\n",
                        l if l.starts_with("set enable") => "SET ENABLE ACK\r\n",
                        _ => "SET WAIT_MODE ACK\r\n",
                    };
                    let _ = s.write_all(answer.as_bytes());
                    asked.push(line);
                }
                asked
            });
            let result = Rsh::connect(&RshConfig {
                address,
                ..RshConfig::default()
            })
            .map(drop);
            (result, asked.join().unwrap_or_default().len())
        };
        assert_eq!(session("SET VERBOSE ACK\n\r"), (Err(RshError::TooOld), 3));
        assert_eq!(session("SET VERBOSE ACK\r\n"), (Ok(()), 5));
    }
}

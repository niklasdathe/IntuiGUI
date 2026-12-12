//! HAL pins through `halcmd` (`halcmd(1)`): one long-running `halcmd -s -k -f` reading
//! commands from standard input, so a read costs a pipe round trip, not a process start.
//!
//! Observed (`docs/bridge/linuxcnc-observed.md`): `getp <pin>` answers one line, the
//! value, or on standard error `<stdin>:<n>: parameter or pin '<name>': not found`; on a
//! pipe the output is block-buffered, so `halcmd` runs under `stdbuf -oL -eL`, with
//! standard error joined to standard output, to answer line by line.

use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

/// A running `halcmd` in command mode.
pub struct HalCmd {
    child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
}

impl HalCmd {
    /// Start `halcmd` from LinuxCNC's `bin` directory (or from `PATH` if `None`).
    pub fn start(linuxcnc_bin: Option<&Path>) -> Result<HalCmd, String> {
        let halcmd = linuxcnc_bin
            .map(|b| b.join("halcmd"))
            .unwrap_or_else(|| "halcmd".into());
        // Errors go to standard error (observed); `2>&1` keeps one answer line per request.
        let mut child = Command::new("sh")
            .arg("-c")
            .arg("exec stdbuf -oL -eL \"$0\" -s -k -f 2>&1")
            .arg(&halcmd)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| format!("cannot start {}: {e}", halcmd.display()))?;
        let stdin = child.stdin.take().ok_or("halcmd has no stdin")?;
        let stdout = child.stdout.take().ok_or("halcmd has no stdout")?;
        Ok(HalCmd {
            child,
            stdin,
            stdout: BufReader::new(stdout),
        })
    }

    /// Read pins, one value string per pin (`None` where the pin does not exist).
    /// All requests are written at once, then one line per request is read.
    pub fn getp(&mut self, pins: &[&str]) -> Result<Vec<Option<String>>, String> {
        let mut batch = String::new();
        for p in pins {
            batch.push_str("getp ");
            batch.push_str(p);
            batch.push('\n');
        }
        self.stdin
            .write_all(batch.as_bytes())
            .and_then(|_| self.stdin.flush())
            .map_err(|e| format!("halcmd: {e}"))?;
        let mut out = Vec::with_capacity(pins.len());
        for _ in pins {
            let mut line = String::new();
            let n = self
                .stdout
                .read_line(&mut line)
                .map_err(|e| format!("halcmd: {e}"))?;
            if n == 0 {
                return Err("halcmd closed its output".into());
            }
            let line = line.trim();
            out.push(if line.contains("not found") {
                None
            } else {
                Some(line.to_string())
            });
        }
        Ok(out)
    }

    /// Set a pin or parameter (`setp <name> <value>`). `halcmd -s` prints nothing on
    /// success, so a missing pin is found by reading it back.
    pub fn setp(&mut self, name: &str, value: &str) -> Result<(), String> {
        self.stdin
            .write_all(format!("setp {name} {value}\n").as_bytes())
            .and_then(|_| self.stdin.flush())
            .map_err(|e| format!("halcmd: {e}"))?;
        match self.getp(&[name])?.pop().flatten() {
            Some(_) => Ok(()),
            None => Err(format!("no pin or parameter {name}")),
        }
    }
}

impl Drop for HalCmd {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

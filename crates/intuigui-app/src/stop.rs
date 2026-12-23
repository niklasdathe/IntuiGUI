//! What a program asks for when it stops itself: the comment before its program stop.
//!
//! `M00` holds a program for the operator (ISO 6983-1), and what to do stands in the comment
//! before it, such as IntuiCAM's "LOAD T2 … BY HAND". A controller only reports "paused" and
//! the line that moved last: LinuxCNC's `motion_line`, observed on the ModuLathe v2 as 0 before
//! the first move and as the last cutting line at each later stop (issue #110). The stop is
//! therefore the next one after that line. When that is not certain, nothing is said.

use intuigui_protocol::{Command, MachineStatus, ProgramState};

/// Follows the commands sent, to tell a stop in the program from a pause by the operator.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct StopWatch {
    /// The program was started from here, so every pause since is accounted for.
    started: bool,
    /// The operator holds it: Pause or One line was pressed last.
    held: bool,
    /// The line last reported.
    line: u32,
    /// Stops already continued from since that line.
    passed: usize,
}

impl StopWatch {
    /// A command the controller accepted.
    pub fn sent(&mut self, c: &Command) {
        match c {
            Command::Run { from_line } => {
                *self = StopWatch {
                    started: from_line.is_none(),
                    ..StopWatch::default()
                };
            }
            Command::Abort | Command::EmergencyStop | Command::PowerOff => {
                *self = StopWatch::default();
            }
            Command::Pause | Command::Step => self.held = true,
            Command::Resume => {
                if !self.held {
                    self.passed += 1;
                }
                self.held = false;
            }
            _ => {}
        }
    }

    /// The latest status.
    pub fn observe(&mut self, s: &MachineStatus) {
        if s.program_line != self.line {
            self.line = s.program_line;
            self.passed = 0;
        }
    }

    /// What `program` asks for, if it is the program itself that stopped.
    pub fn asks(&self, s: &MachineStatus, program: &[String]) -> Option<String> {
        if !self.started || self.held || s.program_state != ProgramState::Paused {
            return None;
        }
        stops_after(program, self.line as usize)
            .into_iter()
            .nth(self.passed)
            .filter(|t| !t.is_empty())
    }
}

/// The comments of the program stops that follow line `after` (1-based, 0 for the start) with
/// no move in between, in order. Ends at a line whose effect cannot be told from its text.
fn stops_after(program: &[String], after: usize) -> Vec<String> {
    let mut out = Vec::new();
    let mut comment: Vec<String> = Vec::new();
    for (i, line) in program.iter().enumerate() {
        let (code, said) = split(line);
        comment.extend(said);
        if code.is_empty() {
            continue;
        }
        let kind = kind(&code);
        if i + 1 >= after && kind == Kind::Stop {
            out.push(comment.join(" "));
        } else if i + 1 > after && kind == Kind::Unsure {
            break;
        }
        comment.clear();
    }
    out
}

#[derive(Debug, PartialEq)]
enum Kind {
    /// `M00`.
    Stop,
    /// Neither moves nor stops.
    Still,
    /// Moves, or may move, stop or jump.
    Unsure,
}

/// The code of a line without its comments, in capitals and without spaces, and the text of
/// its comments (LinuxCNC G-code overview, "Comments" and "Messages").
fn split(line: &str) -> (String, Vec<String>) {
    let (mut code, mut said, mut inside) = (String::new(), Vec::new(), None::<String>);
    for c in line.chars() {
        match (&mut inside, c) {
            (Some(t), ')') => {
                said.push(std::mem::take(t));
                inside = None;
            }
            (Some(t), c) => t.push(c),
            (None, '(') => inside = Some(String::new()),
            (None, ';') => inside = Some(String::new()),
            (None, c) if c.is_whitespace() || c == '%' => {}
            (None, c) => code.push(c.to_ascii_uppercase()),
        }
    }
    said.extend(inside);
    let said = said
        .iter()
        .map(|t| t.trim())
        .map(|t| match t.get(..4) {
            Some(m) if m.eq_ignore_ascii_case("MSG,") => t[4..].trim(),
            _ => t,
        })
        .filter(|t| !t.is_empty())
        .map(String::from)
        .collect();
    (code, said)
}

fn kind(code: &str) -> Kind {
    let mut words: Vec<(char, f64)> = Vec::new();
    let mut rest = code;
    while let Some(letter) = rest.chars().next() {
        let tail = &rest[letter.len_utf8()..];
        let end = tail
            .find(|c: char| !(c.is_ascii_digit() || matches!(c, '.' | '-' | '+')))
            .unwrap_or(tail.len());
        // parameters, expressions, block delete and flow control are not followed
        let Ok(n) = tail[..end].parse::<f64>() else {
            return Kind::Unsure;
        };
        if !letter.is_ascii_alphabetic() || letter == 'O' {
            return Kind::Unsure;
        }
        words.push((letter, n));
        rest = &tail[end..];
    }
    let has = |l: char, n: f64| words.iter().any(|&(a, b)| a == l && (b - n).abs() < 1e-6);
    let sets_only = has('G', 10.0) || has('G', 92.0) || has('G', 52.0);
    let axis = words.iter().any(|(l, _)| "XYZUVWABC".contains(*l));
    // an optional stop holds only when it is switched on; M98 and M99 jump
    let unclear = [1.0, 60.0, 98.0, 99.0].iter().any(|&m| has('M', m));
    if (axis && !sets_only) || unclear || has('G', 28.0) || has('G', 30.0) {
        Kind::Unsure
    } else if has('M', 0.0) {
        Kind::Stop
    } else {
        Kind::Still
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lines(t: &str) -> Vec<String> {
        t.lines().map(String::from).collect()
    }

    // Reference: IntuiCAM's posted program (`tests/programs/scans/SOURCE.md`), and the lines
    // LinuxCNC's `motion_line` gives at its three stops, observed on the ModuLathe v2.
    #[test]
    fn each_stop_of_an_intuicam_program_names_its_tool() {
        let p = lines(include_str!(
            "../tests/programs/scans/collar_shaft.ngc.expected"
        ));
        for (line, says) in [
            (
                0,
                "LOAD T1 SCLCR1212-06 right, turning, facing, chamfering BY HAND, THEN CYCLE START",
            ),
            (
                74,
                "LOAD T2 SDJCR1212-07 right, turning BY HAND, THEN CYCLE START",
            ),
            (
                111,
                "LOAD T7 QA1212R-03 parting and grooving, CK3 BY HAND, THEN CYCLE START",
            ),
        ] {
            assert_eq!(stops_after(&p, line), [says], "line {line}");
        }
        // a move comes before the next stop
        assert!(stops_after(&p, 60).is_empty());
    }

    // Reference: LinuxCNC G-code documentation: M0 pauses, M1 pauses only if the optional stop
    // is on, comments in parentheses or after a semicolon, "(MSG, …)" shows a message.
    #[test]
    fn unclear_stops_say_nothing() {
        let one = |t: &str| stops_after(&lines(t), 0);
        assert_eq!(one("(MSG, turn the part)\nm 0\n"), ["turn the part"]);
        assert_eq!(one("G54 ; ready\nM0 ; close the door"), ["close the door"]);
        assert_eq!(one("(A)\nM00\n(B)\nM00\nG0 X1\n(C)\nM00"), ["A", "B"]);
        assert_eq!(one("G10 L2 P1 X0 Z5\n(A)\nM0"), ["A"]);
        assert_eq!(one("(A)\nM5\nM0"), [""]);
        for t in ["(A)\nM1\n(B)\nM0", "/G0\n(B)\nM0", "o1 call\n(B)\nM0"] {
            assert!(one(t).is_empty(), "{t}");
        }
    }
}

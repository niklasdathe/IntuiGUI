//! What a program asks for when it stops itself: the comment before its program stop.
//!
//! `M00` holds a program for the operator (ISO 6983-1), and what to do stands in the comment
//! before it, such as IntuiCAM's "LOAD T2 … BY HAND". A controller only reports "paused" and
//! the line that moved last: LinuxCNC's `motion_line`, observed on the ModuLathe v2 as 0 before
//! the first move and as the last cutting line at each later stop (issue #110). The stop is
//! therefore the next one after that line. When that is not certain, nothing is said.

use intuigui_protocol::{Axis, Command, Lid, MachineStatus, ProgramState};
use intuigui_words::tr;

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

/// How far (mm) the slide may have given way before it is said. No outside reference: well
/// above what a position reading trembles, below what matters on a bar's stick-out.
const GIVES_WAY: f64 = 0.05;

/// Leads through the stop at which the bar is pulled out against the turret: which hand comes
/// next, from the lid and from the comment IntuiCAM writes before that stop.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct BarPull {
    /// Where the slide stood when the program stopped there (machine Z).
    from: Option<f64>,
    /// The lid was open since.
    opened: bool,
    /// The slide was pushed away.
    pushed: bool,
    /// How far, at most (mm).
    by: f64,
}

impl BarPull {
    /// The next step, if `asks` ([`StopWatch::asks`]) is to pull the bar out.
    pub fn step(&mut self, asks: Option<&str>, s: &MachineStatus) -> Option<String> {
        let out = asks.and_then(pulled_to);
        let z = s.machine_position.iter().find(|(a, _)| *a == Axis::Z);
        let (Some(out), Some((_, z))) = (out, z) else {
            *self = BarPull::default();
            return None;
        };
        let moved = z - *self.from.get_or_insert(*z);
        self.opened |= matches!(s.lid, Some(Lid::Unlocked | Lid::Open));
        // a push on the bar can move a slide whose drive is off; the bar stands where it was
        // pulled to, so it does not help that the slide comes back
        self.pushed |= moved.abs() > GIVES_WAY;
        if self.pushed {
            self.by = self.by.max(moved.abs());
            return Some(tr!(
                "The stop was pushed away by {} mm. Stop the program and start it again.",
                hundredths(self.by)
            ));
        }
        Some(match s.lid {
            Some(Lid::Locked | Lid::WaitsForStandstill) if !self.opened => {
                tr!("Unlock the lid and open it to pull the bar out.").into()
            }
            Some(Lid::Locked | Lid::WaitsForStandstill) => {
                tr!("Bar at the stop, chuck clamped, key out? Then press Continue.").into()
            }
            Some(_) => tr!(
                "Pull the bar out to the stop, {} mm out of the jaws. Clamp it, take the key \
                 out, shut the lid.",
                out
            ),
            None => tr!(
                "Pull the bar out to the stop, {} mm out of the jaws. Clamp it, take the key \
                 out, then press Continue.",
                out
            ),
        })
    }
}

impl BarPull {
    /// Whether the stop was pushed away: the bar stands wrong, so the program must not go on
    /// (issue #199).
    pub fn is_pushed(&self) -> bool {
        self.pushed
    }

    /// Why `command` must not be sent now.
    pub fn refuses(&self, command: &Command) -> Option<&'static str> {
        let goes_on = matches!(command, Command::Resume | Command::Step);
        (self.pushed && goes_on).then_some(tr!(
            "the bar stop was pushed away. Stop the program and start it again"
        ))
    }
}

/// What IntuiCAM's check before the first move asks for, in the words of the screen; any other
/// comment as it stands in the program.
pub fn in_words(asks: String) -> String {
    checks(&asks).unwrap_or(asks)
}

/// The tailstock, the stations and the bar to look at, from the comments IntuiCAM writes one
/// after the other: `Tailstock parked at 440. on its scale` (or `TAILSTOCK MUST STAND AT 440. ON
/// ITS SCALE, QUILL BACK`), `STATION 5 MUST HOLD T9 Bar stop`, `THE BAR MUST NOT STAND FARTHER OUT OF THE JAWS THAN 63
/// MM`, `CHECK, THEN CYCLE START`.
fn checks(asks: &str) -> Option<String> {
    let mut rest = asks.strip_suffix("CHECK, THEN CYCLE START")?.trim();
    let mut say = Vec::new();
    if let Some((stations, bar)) = rest.split_once("THE BAR MUST NOT STAND FARTHER OUT") {
        let out = bar.trim().strip_prefix("OF THE JAWS THAN ")?;
        let out = out.strip_suffix(" MM")?;
        out.parse::<f64>().ok()?;
        say.push(tr!(
            "The bar must not stand out more than {out} mm from the jaws."
        ));
        rest = stations.trim();
    }
    let mut held = Vec::new();
    let tail = [
        ("Tailstock parked at ", " on its scale"),
        ("TAILSTOCK MUST STAND AT ", " ON ITS SCALE, QUILL BACK"),
    ];
    for (before, after) in tail {
        if let Some((at, more)) = rest.strip_prefix(before).and_then(|t| t.split_once(after)) {
            let at = at.trim_end_matches('.');
            at.parse::<f64>().ok()?;
            held.push(tr!(
                "The tailstock must stand at {at} on its scale, quill back."
            ));
            rest = more.trim();
        }
    }
    let stations = rest.split("STATION ").map(str::trim);
    for s in stations.filter(|s| !s.is_empty()) {
        let (station, tool) = s.split_once(" MUST HOLD ")?;
        station.parse::<u32>().ok()?;
        held.push(tr!("Station {station} must hold {tool}."));
    }
    held.append(&mut say);
    if held.is_empty() {
        return None;
    }
    held.push(tr!("Check it, then press Continue.").into());
    Some(held.join(" "))
}

/// Hundredths of a mm, as a hand's push is told.
fn hundredths(v: f64) -> String {
    format!("{v:.2}")
}

/// How far the bar stands out once it is pulled to the stop, from IntuiCAM's comment.
fn pulled_to(asks: &str) -> Option<&str> {
    let (_, t) = asks.split_once("PULL THE BAR OUT")?;
    let (_, t) = t.split_once("STANDS ")?;
    let (out, _) = t.split_once(" MM")?;
    out.parse::<f64>().ok()?;
    Some(out.trim_end_matches('.'))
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
    let mut rest = line.chars();
    while let Some(c) = rest.next() {
        match (&mut inside, c) {
            (Some(t), ')') => {
                said.push(std::mem::take(t));
                inside = None;
            }
            (Some(t), c) => t.push(c),
            (None, '(') => inside = Some(String::new()),
            // to the end of the line, brackets and all
            (None, ';') => said.push(rest.by_ref().collect()),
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
    use intuigui_backend_mock::{MockConfig, MockLathe};
    use intuigui_controller::Controller;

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
        // after a semicolon the whole line is a comment, brackets and all
        assert_eq!(one("; diameter (G7). At M0 wait\nG7\n(A)\nM0"), ["A"]);
        assert_eq!(one("(A)\nM00\n(B)\nM00\nG0 X1\n(C)\nM00"), ["A", "B"]);
        assert_eq!(one("G10 L2 P1 X0 Z5\n(A)\nM0"), ["A"]);
        assert_eq!(one("(A)\nM5\nM0"), [""]);
        for t in ["(A)\nM1\n(B)\nM0", "/G0\n(B)\nM0", "o1 call\n(B)\nM0"] {
            assert!(one(t).is_empty(), "{t}");
        }
    }

    // Reference: the stop in IntuiCAM's posted program (`tests/programs/steps/SOURCE.md`).
    #[test]
    fn a_stop_pushed_away_is_told_and_other_stops_are_not_led_through() {
        let p = lines(include_str!(
            "../tests/programs/steps/collar_shaft_bar_stop.ngc.expected"
        ));
        let at = p.iter().take_while(|l| !l.contains("PULL THE BAR OUT"));
        let at = at.count();
        // the line before the comment is the last move
        let says = stops_after(&p, at);
        assert_eq!(pulled_to(&says[0]), Some("69"));
        let mut lathe = MockLathe::new(MockConfig::intui_lathe());
        let mut s = lathe.status().unwrap_or_else(|e| panic!("{e}"));
        s.machine_position = vec![(Axis::X, 0.0), (Axis::Z, -51.0)];
        s.lid = Some(Lid::Open);
        let mut b = BarPull::default();
        assert!(b.step(Some("TURN THE PART AROUND"), &s).is_none());
        assert!(b.step(None, &s).is_none());
        let pull = b.step(Some(&says[0]), &s).unwrap_or_default();
        assert!(pull.contains("69 mm out of the jaws"), "{pull}");
        s.machine_position[1].1 = -49.8;
        s.lid = Some(Lid::Locked);
        let moved = b.step(Some(&says[0]), &s).unwrap_or_default();
        assert!(moved.contains("pushed away by 1.20 mm"), "{moved}");
        // the bar was pulled out to where the stop stood then, so it stays wrong
        assert!(b.is_pushed() && b.refuses(&Command::Resume).is_some());
        assert!(b.refuses(&Command::Step).is_some() && b.refuses(&Command::Abort).is_none());
        s.machine_position[1].1 = -51.0;
        let back = b.step(Some(&says[0]), &s).unwrap_or_default();
        assert!(back.contains("pushed away by 1.20 mm"), "{back}");
        // the program was stopped
        assert!(b.step(None, &s).is_none() && !b.is_pushed());
    }

    // Reference: the first stop in IntuiCAM's posted program (`tests/programs/steps/SOURCE.md`).
    #[test]
    fn the_check_before_the_first_move_is_told_in_words() {
        let p = lines(include_str!(
            "../tests/programs/steps/collar_shaft_bar_stop.ngc.expected"
        ));
        let first = stops_after(&p, 0).remove(0);
        assert_eq!(
            in_words(first),
            "The tailstock must stand at 440 on its scale, quill back. Station 5 must hold T9 Bar stop. The bar must not stand out more than 63 mm from the \
             jaws. Check it, then press Continue."
        );
        for other in [
            "LOAD T1 A BY HAND, THEN CYCLE START",
            "CHECK, THEN CYCLE START",
        ] {
            assert_eq!(in_words(other.into()), other);
        }
    }
}

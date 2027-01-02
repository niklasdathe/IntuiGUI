//! What a program asks for when it stops itself: the comment before its program stop.
//!
//! `M00` holds a program for the operator (ISO 6983-1), and what to do stands in the comment
//! before it, such as IntuiCAM's "LOAD T2 … BY HAND". A controller only reports "paused" and
//! the line that moved last: LinuxCNC's `motion_line`, observed on the ModuLathe v2 as 0 before
//! the first move and as the last cutting line at each later stop (issue #110). The stop is
//! therefore the next one after that line. When that is not certain, nothing is said.
//!
//! IntuiCAM's bar stop program does not hold where the lid has to be opened: an open lid ends
//! every program on the Intui lathe. It ends (`M02` inside a condition), says in a `(MSG, …)`
//! what to do, and goes on from there when it is started again (IntuiCAM #704). [`Stops`] knows
//! those ends from the last one, and [`BetweenStarts`] leads the operator to the next start.

use intuicam_nc::StopKind;
use intuigui_protocol::{Command, Lid, MachineStatus, ProgramState};
use intuigui_viewer::backplot::read_program;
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

    /// What `program`, which has the stops `stops`, asks for, if it stopped itself.
    pub fn asks(&self, s: &MachineStatus, program: &[String], stops: &Stops) -> Option<String> {
        if !self.started || self.held || s.program_state != ProgramState::Paused {
            return None;
        }
        stops_after(program, stops, self.line as usize)
            .into_iter()
            .nth(self.passed)
            .filter(|a| !a.ends && !a.says.is_empty())
            .map(|a| a.says)
    }
}

/// Where a program stops for the operator, as IntuiCAM's reader runs it, conditions included.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Stops {
    /// The lines of the program stops it comes to; `None` if it could not be read.
    holds: Option<Vec<usize>>,
    /// The lines where it ends to be started again.
    ends: Vec<usize>,
}

impl Stops {
    /// Reads the program `text`.
    pub fn of(text: &str) -> Stops {
        let Ok(program) = read_program(text) else {
            return Stops::default();
        };
        let of = |kind: StopKind| {
            let stops = program.stops.iter().filter(move |s| s.kind == kind);
            stops.map(|s| s.line).collect()
        };
        Stops {
            holds: Some(of(StopKind::Program)),
            ends: of(StopKind::StartAgain),
        }
    }

    /// What `program` says to do before it is started again, if it has ended for that: `line`
    /// is the line of its last move.
    pub fn ended_at(&self, program: &[String], line: usize) -> Option<String> {
        let next = stops_after(program, self, line).into_iter().next();
        next.filter(|a| line > 0 && a.ends).map(|a| a.says)
    }
}

/// One stop of a program.
#[derive(Debug, Clone, PartialEq)]
struct Ask {
    /// The program ends there and is started again.
    ends: bool,
    /// The comment before it.
    says: String,
}

/// The program's stops that follow line `after` (1-based, 0 for the start) with no move in
/// between, in order. Ends at a line whose effect cannot be told from its text. Conditions are
/// passed over in a program that was read: `stops` says which stops it comes to.
fn stops_after(program: &[String], stops: &Stops, after: usize) -> Vec<Ask> {
    let mut out = Vec::new();
    let mut comment: Vec<String> = Vec::new();
    for (i, line) in program.iter().enumerate() {
        let (code, said) = split(line);
        comment.extend(said);
        if code.is_empty() {
            continue;
        }
        let ends = stops.ends.contains(&(i + 1));
        let kind = match (&stops.holds, kind(&code)) {
            (Some(holds), Kind::Stop) if !holds.contains(&(i + 1)) => Kind::Still,
            (Some(_), Kind::Unsure) if only_asks(&code) => Kind::Still,
            (_, kind) => kind,
        };
        if i + 1 >= after && (ends || kind == Kind::Stop) {
            let says = comment.join(" ");
            out.push(Ask { ends, says });
        }
        if i + 1 > after && (ends || kind == Kind::Unsure) {
            break;
        }
        comment.clear();
    }
    out
}

/// Leads from the end of a program that is started again to that start: which hand comes next,
/// from the lid and from the message IntuiCAM writes before that end.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct BetweenStarts {
    /// The lid was open since.
    opened: bool,
}

impl BetweenStarts {
    /// The next step. `says`: what the program said when it ended ([`Stops::ended_at`]);
    /// `ready`: it can be started now. `None`: what the machine needs comes first.
    pub fn step(&mut self, says: Option<&str>, s: &MachineStatus, ready: bool) -> Option<String> {
        let Some(says) = says else {
            *self = BetweenStarts::default();
            return None;
        };
        self.opened |= matches!(s.lid, Some(Lid::Unlocked | Lid::Open));
        let shut = matches!(s.lid, Some(Lid::Locked | Lid::WaitsForStandstill));
        if let Some(out) = pulled_to(says) {
            return match s.lid {
                _ if shut && !self.opened => {
                    Some(tr!("Unlock the lid and open it to pull the bar out.").into())
                }
                _ if shut => ready.then(|| {
                    tr!("Bar at the stop, chuck clamped, key out? Then press Run program.").into()
                }),
                Some(_) => Some(tr!(
                    "Pull the bar out to the stop, {} mm out of the jaws. Clamp it, take the \
                     key out, shut the lid.",
                    out
                )),
                None => Some(tr!(
                    "Pull the bar out to the stop, {} mm out of the jaws. Clamp it, take the \
                     key out, then press Run program.",
                    out
                )),
            };
        }
        let Some(change) = changed_by_hand(says) else {
            return Some(says.into());
        };
        match s.lid {
            _ if shut && !self.opened => {
                Some(tr!("Unlock the lid and open it to change the tool.").into())
            }
            _ if shut => {
                ready.then(|| tr!("Tool changed, lid shut? Then press Run program.").into())
            }
            _ => Some(change),
        }
    }

    /// Whether the hand has yet to go to the work, so that the program must not start: the lid
    /// was not open since it ended.
    pub fn is_waiting(&self, s: &MachineStatus) -> bool {
        s.lid.is_some() && !self.opened
    }
}

/// How the program IntuiCAM posts refuses to go on from a bar stop that was pushed away (its
/// `(ABORT, …)`), in the words of the screen; `None` for any other error.
pub fn refused(error: &str) -> Option<String> {
    let (_, t) = error.split_once("THE STOP WAS PUSHED ")?;
    let (by, t) = t.split_once(" MM ALONG Z")?;
    let (_, t) = t.split_once("MOVE Z ")?;
    let (back, _) = t.split_once(" MM TOWARDS THE TAILSTOCK AND START AGAIN")?;
    let (by, back) = (by.parse::<f64>().ok()?.abs(), back.parse::<f64>().ok()?);
    Some(tr!(
        "The stop was pushed away by {by:.2} mm, so the bar is not in its place. Move Z {back} \
         mm towards the tailstock, then run the program again."
    ))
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

/// The change of the tool in the stop's station, from IntuiCAM's message `STATION 5: TAKE OUT T9
/// Bar stop, PUT IN T2 … BY HAND, SHUT THE LID, THEN START THIS PROGRAM AGAIN`.
fn changed_by_hand(says: &str) -> Option<String> {
    let t = says.strip_prefix("STATION ")?;
    let t = t.strip_suffix(", SHUT THE LID, THEN START THIS PROGRAM AGAIN")?;
    let (station, t) = t.split_once(": TAKE OUT ")?;
    station.parse::<u32>().ok()?;
    let Some((old, new)) = t.split_once(", PUT IN ") else {
        return Some(tr!("Station {station}: take out {t}. Shut the lid."));
    };
    let new = new.strip_suffix(" BY HAND")?;
    Some(tr!(
        "Station {station}: take out {old}, put in {new}. Shut the lid."
    ))
}

/// How far the bar stands out once it is pulled to the stop, from IntuiCAM's message.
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

/// Whether a line only looks at parameters or sets named ones: `O… if` and its like, `#<…> = …`.
fn only_asks(code: &str) -> bool {
    let word = code.strip_prefix('O').map(|t| match t.split_once('>') {
        Some((_, word)) if t.starts_with('<') => word,
        _ => t.trim_start_matches(|c: char| c.is_ascii_digit()),
    });
    let conditions = ["IF[", "ELSEIF[", "ELSE", "ENDIF"];
    word.is_some_and(|w| conditions.iter().any(|c| w.starts_with(c))) || code.starts_with("#<")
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

    fn told(p: &[String], after: usize) -> Vec<String> {
        let found = stops_after(p, &Stops::default(), after);
        found.into_iter().map(|a| a.says).collect()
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
            assert_eq!(told(&p, line), [says], "line {line}");
        }
        // a move comes before the next stop
        assert!(told(&p, 60).is_empty());
    }

    // Reference: LinuxCNC G-code documentation: M0 pauses, M1 pauses only if the optional stop
    // is on, comments in parentheses or after a semicolon, "(MSG, …)" shows a message.
    #[test]
    fn unclear_stops_say_nothing() {
        let one = |t: &str| told(&lines(t), 0);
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

    fn posted() -> (Vec<String>, Stops) {
        let text = include_str!("../tests/programs/steps/collar_shaft_bar_stop.ngc.expected");
        (lines(text), Stops::of(text))
    }

    // Reference: IntuiCAM's posted program (`tests/programs/steps/SOURCE.md`): the line that
    // brings the stop to the bar comes right before the message, and the bar then stands 69 mm out.
    #[test]
    fn the_end_that_asks_for_a_second_start_is_told_from_the_last_one() {
        let (p, stops) = posted();
        let says = (p.iter()).position(|l| l.starts_with("(MSG, PULL THE BAR OUT"));
        let brought = says.unwrap_or_default();
        let said = stops.ended_at(&p, brought).unwrap_or_default();
        assert_eq!(pulled_to(&said), Some("69"));
        // stopped before it moved, on the way there, after the second start, at the last move
        for line in [0, brought - 1, brought + 10, p.len() - 1] {
            assert_eq!(stops.ended_at(&p, line), None, "line {line}");
        }
    }

    // Reference: LinuxCNC documentation, "O Codes": only the branch that holds is run.
    #[test]
    fn a_stop_in_a_branch_that_is_not_run_is_not_told() {
        let one = |t: &str| {
            let t = format!("G7 G18 G21 G40 G80 G90 G95\n{t}\nG0 X1 Z1\nM2\n");
            let found = stops_after(&lines(&t), &Stops::of(&t), 0);
            found.into_iter().map(|a| a.says).collect::<Vec<_>>()
        };
        let branches =
            |v: u32| format!("#<a> = {v}\nO1 if [#<a> EQ 1]\n(A)\nM0\nO1 else\n(B)\nM0\nO1 endif");
        assert_eq!(one(&branches(1)), ["A"]);
        assert_eq!(one(&branches(2)), ["B"]);
    }

    // Reference: IntuiCAM's messages (its `intuicam-post`, `pull_bar`); the words are our own.
    #[test]
    fn each_hand_between_two_starts_is_told() {
        let (p, stops) = posted();
        let at = p.iter().take_while(|l| !l.contains("PULL THE BAR OUT"));
        let pull = stops.ended_at(&p, at.count()).unwrap_or_default();
        let change = "STATION 5: TAKE OUT T9 Bar stop, PUT IN T2 Drill 12 BY HAND, SHUT THE LID, \
                      THEN START THIS PROGRAM AGAIN";
        let mut lathe = MockLathe::new(MockConfig::intui_lathe());
        let mut s = lathe.status().unwrap_or_else(|e| panic!("{e}"));
        for (says, first, open, last) in [
            (
                pull.as_str(),
                "open it to pull the bar out",
                "69 mm out of the jaws",
                "key out? Then press Run program",
            ),
            (
                change,
                "open it to change the tool",
                "Station 5: take out T9 Bar stop, put in T2 Drill 12.",
                "Then press Run program",
            ),
        ] {
            let mut b = BetweenStarts::default();
            let mut told = |lid, ready| {
                s.lid = Some(lid);
                let step = b.step(Some(says), &s, ready);
                (step.unwrap_or_default(), b.is_waiting(&s))
            };
            let (text, waits) = told(Lid::Locked, true);
            assert!(text.contains(first) && waits, "{text}");
            let (text, waits) = told(Lid::Open, false);
            assert!(text.contains(open) && !waits, "{text}");
            // switched off by the lid: that comes first
            assert_eq!(told(Lid::Locked, false), (String::new(), false));
            let (text, waits) = told(Lid::Locked, true);
            assert!(text.contains(last) && !waits, "{text}");
            // started
            assert!(b.step(None, &s, true).is_none() && b == BetweenStarts::default());
        }
        let other = "TURN THE PART AROUND";
        let said = BetweenStarts::default().step(Some(other), &s, true);
        assert_eq!(said.as_deref(), Some(other));
    }

    // Reference: the `(ABORT, …)` in IntuiCAM's posted program, with the value LinuxCNC puts in.
    #[test]
    fn a_stop_pushed_away_is_told_in_words() {
        let (p, _) = posted();
        let abort = p.iter().find(|l| l.starts_with("(ABORT, "));
        let abort = abort.map_or("", |l| &l[8..l.len() - 1]);
        assert!(abort.contains("%.2f#<pushed>"), "{abort}");
        let said = refused(&abort.replace("%.2f#<pushed>", "-1.20")).unwrap_or_default();
        assert!(
            said.contains("by 1.20 mm") && said.contains("Move Z 10 mm"),
            "{said}"
        );
        assert_eq!(refused("joint 0 following error"), None);
    }

    // Reference: the first stop in IntuiCAM's posted program (`tests/programs/steps/SOURCE.md`).
    #[test]
    fn the_check_before_the_first_move_is_told_in_words() {
        let (p, stops) = posted();
        let first = stops_after(&p, &stops, 0).remove(0);
        assert_eq!(
            in_words(first.says),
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

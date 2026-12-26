//! A plain program read back before it runs (roadmap 3.3, issue #148).
//!
//! IntuiCAM checks the programs it posts and says so in their job file ([`crate::job`]). A
//! program written by hand has none, so this module reads it with IntuiCAM's reader
//! (`intuicam-nc`, which IntuiCAM compares motion for motion with LinuxCNC's own interpreter)
//! and holds it against the machine as it is set up now ([`Setup`]).
//!
//! What it finds has two weights:
//!
//! * **Critical** blocks the start: the controller is sure to stop the program part-way, in
//!   the middle of a cut perhaps. That is a move past the axis limits, or a tool the tool
//!   table does not have.
//! * **Quality** is a warning: it may be meant that way, or the controller holds it back. That
//!   is a cut with the spindle stopped (IntuiCAM's release gate blocks its own programs for
//!   it; here the operator may start the spindle by hand), a speed above the spindle's top
//!   speed, and constant surface speed without a highest speed.
//!
//! The reader is strict: it refuses every word outside the subset it knows, some of which the
//! controller does run (subroutines, `G91`, `G20`). Such a program is reported as not checked,
//! with the line, and may start.
//!
//! Collisions with the bar, the chuck and the tools are not checked: a plain program says
//! nothing about them.

use intuicam_geom::lathe::Zr;
use intuicam_job::{Finding, Severity, Source};
use intuicam_nc::limits::{arc_bounds, tool_envelopes};
use intuicam_nc::read::SpindleSpeed;
use intuicam_nc::{Dialect, Motion, MotionKind, NcProgram};
use intuigui_protocol::{
    Axis, AxisLimit, AxisValues, MachineStatus, ProgramState, SpindleDirection, ToolEntry,
    TopSpeed, WORK_OFFSETS,
};
use intuigui_words::tr;

/// How far past a limit a move must go to count, mm: positions in the status and words in
/// programs are rounded to about this.
pub const LIMIT_TOLERANCE_MM: f64 = 0.001;

/// What was not checked, said with every program read back.
#[must_use]
pub fn not_checked() -> &'static str {
    tr!(
        "Collisions with the bar, the chuck and the tools are not checked. \
                               IntuiCAM checks them for the programs it makes."
    )
}

/// The machine as it is set up now, as far as a program depends on it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Setup {
    /// Limits of the axes.
    pub limits: Vec<AxisLimit>,
    /// Top speed of the spindle.
    pub top_speed: Option<TopSpeed>,
    /// Number of the active work offset (1 = `G54`), if the controller says.
    pub work_offset: Option<u8>,
    /// The active work offset, mm.
    pub zero: Zr,
    /// The tool offset in use, mm.
    pub tool_offset: Zr,
    /// Tool in use, 0 for none.
    pub tool: u32,
    /// The spindle turns.
    pub spindle_turns: bool,
    /// Every tool in the tool table with its offset, mm; `None` before the table was read.
    pub tools: Option<Vec<(u32, Zr)>>,
}

/// Positions are compared to a tenth of a micrometre, so that rounding in the status does
/// not look like a new set-up.
fn steady(v: f64) -> f64 {
    (v * 1e4).round() / 1e4
}

fn point(v: &AxisValues) -> Zr {
    let of = |a: Axis| v.iter().find(|(x, _)| *x == a).map_or(0.0, |(_, v)| *v);
    Zr::new(of(Axis::Z), of(Axis::X))
}

impl Setup {
    /// Takes what the status says about the set-up. While something runs or moves the
    /// values belong to that, not to the next start, and the earlier ones stay.
    pub fn observe(&mut self, s: &MachineStatus) {
        if s.program_state != ProgramState::Idle || s.velocity.unwrap_or(0.0) != 0.0 {
            return;
        }
        let zero = point(&s.work_offset);
        let (machine, work) = (point(&s.machine_position), point(&s.work_position));
        self.zero = Zr::new(steady(zero.z), steady(zero.r));
        // the work position is the machine's less the work offset and the tool offset
        self.tool_offset = Zr::new(
            steady(machine.z - work.z - zero.z),
            steady(machine.r - work.r - zero.r),
        );
        self.work_offset = s.work_offset_number();
        self.tool = s.tool.unwrap_or(0);
        self.spindle_turns = s
            .spindles
            .first()
            .is_some_and(|s| s.direction != SpindleDirection::Stopped);
    }

    /// Takes the controller's tool table.
    pub fn take_tools(&mut self, table: Option<&[ToolEntry]>) {
        self.tools = table.map(|t| {
            t.iter()
                .map(|e| (e.number, Zr::new(e.z_offset, e.x_offset)))
                .collect()
        });
    }
}

/// `text` with one space before each word. LinuxCNC ignores spaces and tabs in a block, so
/// `G0X40 Z 5` is `G0 X40 Z5` (LinuxCNC documentation, "G-code overview", "Format of a line");
/// IntuiCAM's reader wants them apart. Comments, and lines with parameters, expressions,
/// subroutines or a block delete, stay as they are: the reader refuses those with its own
/// words. Every line keeps its number.
#[must_use]
pub fn spaced(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + text.len() / 4);
    for (i, line) in text.split('\n').enumerate() {
        if i > 0 {
            out.push('\n');
        }
        let code = without_comments(line);
        let first = code.trim_start().chars().next();
        if code.contains(['#', '[', '<', '=', '/']) || matches!(first, Some('o' | 'O')) {
            out.push_str(line);
            continue;
        }
        let mut inside = false;
        let mut rest = false;
        for c in line.chars() {
            let comment = rest || inside || matches!(c, '(' | ';');
            match c {
                '(' if !rest => inside = true,
                ')' if !rest => inside = false,
                ';' if !inside => rest = true,
                _ => {}
            }
            if comment || !c.is_whitespace() {
                if !comment && c.is_ascii_alphabetic() {
                    out.push(' ');
                }
                out.push(c);
            }
        }
    }
    out
}

/// A line without its `(…)` and `;` comments.
fn without_comments(line: &str) -> String {
    let mut inside = false;
    let mut out = String::new();
    for c in line.chars() {
        match c {
            ';' if !inside => break,
            '(' => inside = true,
            ')' if inside => inside = false,
            _ if !inside => out.push(c),
            _ => {}
        }
    }
    out
}

/// What a line says about offsets and the spindle. The reader keeps none of it per motion.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
struct Words {
    /// `M6`: the tool changes.
    change: bool,
    /// `G43` (true) or `G49`.
    tool_offset: Option<bool>,
    /// `G54` (1) to `G59` (6).
    work_offset: Option<u8>,
    /// `M3`, `M4`, `M5` or `M6`: the program has the spindle in hand from here.
    spindle: bool,
}

impl Words {
    fn of(line: &str) -> Words {
        let mut w = Words::default();
        for word in without_comments(line).split_whitespace() {
            let word = word.to_ascii_uppercase();
            let Some((letter, number)) = word.split_at_checked(1) else {
                continue;
            };
            let Ok(n) = number.parse::<u8>() else {
                continue;
            };
            match (letter, n) {
                ("M", 6) => (w.change, w.spindle) = (true, true),
                ("M", 3..=5) => w.spindle = true,
                ("G", 43) => w.tool_offset = Some(true),
                ("G", 49) => w.tool_offset = Some(false),
                ("G", 54..=59) => w.work_offset = Some(n - 53),
                _ => {}
            }
        }
        w
    }
}

/// A plain program, read.
pub struct Plain {
    program: Result<NcProgram, String>,
    words: Vec<Words>,
}

/// What reading a plain program back found.
#[derive(Debug, Clone, PartialEq)]
pub struct Checked {
    /// Why the program could not be read, with the line.
    pub unread: Option<String>,
    /// The findings, the worst first, then in the order of their lines.
    pub findings: Vec<Finding>,
}

impl Checked {
    /// The worst thing found.
    #[must_use]
    pub fn worst(&self) -> Option<Severity> {
        self.findings.iter().map(|f| f.severity).max()
    }

    /// How many findings have this severity.
    #[must_use]
    pub fn count(&self, severity: Severity) -> usize {
        let same = |f: &&Finding| f.severity == severity;
        self.findings.iter().filter(same).count()
    }

    /// Why the program does not start, if it does not.
    #[must_use]
    pub fn why_not(&self) -> Option<&str> {
        self.findings
            .iter()
            .find(|f| f.severity == Severity::Critical)
            .map(|f| f.message.as_str())
    }
}

/// Millimetres without needless zeros.
fn mm(v: f64) -> String {
    let s = format!("{v:.3}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s == "-0" { "0" } else { s }.to_string()
}

/// The least and greatest point of a motion.
fn bounds(m: &Motion) -> (Zr, Zr) {
    match m.kind {
        MotionKind::Arc {
            clockwise, centre, ..
        } => {
            let (z0, z1, r0, r1) = arc_bounds(m.from, m.to, centre, clockwise);
            (Zr::new(z0, r0), Zr::new(z1, r1))
        }
        MotionKind::ThreadCycle(_) => {
            let only = NcProgram {
                motions: vec![Motion {
                    tool: Some(0),
                    ..*m
                }],
                ..NcProgram::default()
            };
            tool_envelopes(&only).first().map_or((m.from, m.to), |e| {
                (Zr::new(e.z_min, e.r_min), Zr::new(e.z_max, e.r_max))
            })
        }
        _ => (
            Zr::new(m.from.z.min(m.to.z), m.from.r.min(m.to.r)),
            Zr::new(m.from.z.max(m.to.z), m.from.r.max(m.to.r)),
        ),
    }
}

/// Findings in the order of their lines, one of each kind.
#[derive(Default)]
struct Found(Vec<(String, Finding)>);

impl Found {
    fn say(&mut self, kind: impl Into<String>, severity: Severity, message: String) {
        let kind = kind.into();
        if self.0.iter().any(|(k, _)| *k == kind) {
            return;
        }
        let finding = Finding {
            source: Source::Readback,
            severity,
            message,
        };
        self.0.push((kind, finding));
    }

    fn worst_first(self) -> Vec<Finding> {
        let mut v: Vec<Finding> = self.0.into_iter().map(|(_, f)| f).collect();
        v.sort_by_key(|f| std::cmp::Reverse(f.severity));
        v
    }
}

impl Plain {
    /// Reads `text` as a LinuxCNC (RS274NGC) lathe program.
    #[must_use]
    pub fn read(text: &str) -> Plain {
        let text = spaced(text);
        Plain {
            program: intuicam_nc::read(&text, Dialect::LinuxCnc).map_err(|e| {
                let what = crate::intuicam::say(e.message.trim_end_matches('.'));
                tr!("Line {}: {what}.", e.line)
            }),
            words: text.lines().map(Words::of).collect(),
        }
    }

    /// Holds the program against the machine.
    #[must_use]
    pub fn check(&self, setup: &Setup) -> Checked {
        let mut found = Found::default();
        let unread = match &self.program {
            Ok(p) => {
                missing_tools(p, setup, &mut found);
                self.motions(p, setup, &mut found);
                None
            }
            Err(e) => Some(e.clone()),
        };
        found.say("collisions", Severity::Info, not_checked().into());
        Checked {
            unread,
            findings: found.worst_first(),
        }
    }

    fn motions(&self, p: &NcProgram, setup: &Setup, found: &mut Found) {
        if setup.limits.is_empty() {
            let text = tr!(
                "The machine does not say how far its axes may go, so the program was \
                        not checked for that."
            );
            found.say("no limits", Severity::Info, text.into());
        }
        // what is in force at the motion's line; `None`: not known
        let mut tool = Some(setup.tool);
        let mut tool_offset = Some(setup.tool_offset);
        let mut zero = Some(setup.zero);
        let mut spindle_turns = setup.spindle_turns;
        let mut lines = self.words.iter().enumerate().peekable();
        for m in &p.motions {
            // a line's words take effect before its motion ("Order of Execution")
            while let Some((i, w)) = lines.next_if(|(i, _)| *i < m.line) {
                if w.change {
                    let selected = p.selected_tools.iter().rfind(|(line, _)| *line <= i + 1);
                    tool = selected.map(|(_, t)| *t);
                }
                match w.tool_offset {
                    Some(true) => tool_offset = tool.and_then(|t| offset_of(t, setup)),
                    Some(false) => tool_offset = Some(Zr::new(0.0, 0.0)),
                    None => {}
                }
                if let Some(n) = w.work_offset {
                    zero = (setup.work_offset == Some(n)).then_some(setup.zero);
                    if zero.is_none() && !setup.limits.is_empty() {
                        let name = WORK_OFFSETS[usize::from(n) - 1];
                        let text = tr!(
                            "Line {} changes to {name}, which is not in use now. The moves \
                             after it were not checked against the machine's limits.",
                            i + 1
                        );
                        found.say(name, Severity::Info, text);
                    }
                }
                if w.spindle {
                    spindle_turns = false;
                }
            }
            limits(m, zero, tool_offset, &setup.limits, found);
            spindle(m, spindle_turns, setup.top_speed, found);
        }
    }
}

/// The offset of a tool; 0 without a tool, `None` when the table does not say.
fn offset_of(tool: u32, setup: &Setup) -> Option<Zr> {
    if tool == 0 {
        return Some(Zr::new(0.0, 0.0));
    }
    let tools = setup.tools.as_ref()?;
    tools.iter().find(|(n, _)| *n == tool).map(|(_, o)| *o)
}

fn missing_tools(p: &NcProgram, setup: &Setup, found: &mut Found) {
    if p.selected_tools.is_empty() {
        return;
    }
    let Some(tools) = &setup.tools else {
        let text = tr!(
            "The machine's tool table was not read, so the program's tools were not \
                    checked."
        );
        found.say("no table", Severity::Info, text.into());
        return;
    };
    for (line, t) in &p.selected_tools {
        if *t != 0 && !tools.iter().any(|(n, _)| n == t) {
            found.say(
                format!("T{t}"),
                Severity::Critical,
                tr!("Line {line} calls T{t}, which is not in the machine's tool table."),
            );
        }
    }
}

/// Whether the motion stays within the machine's limits.
fn limits(
    m: &Motion,
    zero: Option<Zr>,
    tool_offset: Option<Zr>,
    limits: &[AxisLimit],
    found: &mut Found,
) {
    let (lo, hi) = bounds(m);
    let shift = zero.zip(tool_offset).map(|(a, b)| a + b);
    for l in limits {
        let span = match (l.axis, shift) {
            // `G53`: a machine coordinate, which nothing shifts
            (Axis::X, _) if m.machine_x => (m.to.r, m.to.r),
            (Axis::X, Some(s)) => (lo.r + s.r, hi.r + s.r),
            (Axis::Z, Some(s)) => (lo.z + s.z, hi.z + s.z),
            _ => continue,
        };
        for (side, past) in [
            (tr!("lower"), l.min - span.0),
            (tr!("upper"), span.1 - l.max),
        ] {
            if past > LIMIT_TOLERANCE_MM {
                let axis = l.axis.letter();
                found.say(
                    format!("{axis} {side}"),
                    Severity::Critical,
                    tr!(
                        "Line {} goes {} mm past the {side} {axis} limit. That is with the zero \
                         point and tool offsets as they are now.",
                        m.line,
                        mm(past)
                    ),
                );
            }
        }
    }
}

/// Whether the spindle turns when the motion cuts, and not faster than it can.
fn spindle(m: &Motion, turns: bool, top: Option<TopSpeed>, found: &mut Found) {
    let line = m.line;
    if !m.spindle.running {
        if !matches!(m.kind, MotionKind::Rapid) && m.from != m.to && !turns {
            let text = tr!("Line {line} moves at a feed while the spindle stands still.");
            found.say("still", Severity::Quality, text);
        }
        return;
    }
    let speed = match m.spindle.speed {
        Some(SpindleSpeed::Rpm(s)) => s,
        Some(SpindleSpeed::Css {
            max_rpm: Some(d), ..
        }) => d,
        Some(SpindleSpeed::Css { max_rpm: None, .. }) => {
            let text = tr!(
                "Line {line} runs at constant surface speed (G96) without a highest speed (D): \
                 near the centre the spindle goes as fast as it can."
            );
            found.say("no highest speed", Severity::Quality, text);
            return;
        }
        None => return,
    };
    let most = top.map(|t| {
        if m.spindle.clockwise {
            t.forward
        } else {
            t.reverse
        }
    });
    if let Some(most) = most.filter(|most| speed > *most) {
        let text = tr!(
            "Line {line} asks for {speed:.0} rpm. This spindle turns at {most:.0} rpm at most."
        );
        found.say("too fast", Severity::Quality, text);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The ModuLathe v2 of `linuxcnc-lathe-sim` (`configs/modulathe_v2`): limits, top speed.
    fn modulathe() -> Setup {
        let limit = |axis, min, max| AxisLimit { axis, min, max };
        Setup {
            limits: vec![limit(Axis::X, -5.0, 67.0), limit(Axis::Z, -120.0, 280.0)],
            top_speed: Some(TopSpeed {
                forward: 2000.0,
                reverse: 1500.0,
            }),
            work_offset: Some(1),
            tools: Some(vec![(1, Zr::new(0.0, 0.0)), (2, Zr::new(-30.0, 10.0))]),
            ..Setup::default()
        }
    }

    const HEAD: &str = "G21 G18 G90 G7 G94 F100\n";

    fn check(program: &str, setup: &Setup) -> Checked {
        let c = Plain::read(&format!("{HEAD}{program}\nM30\n")).check(setup);
        assert_eq!(c.unread, None, "{program}");
        c
    }

    fn found(program: &str, setup: &Setup, severity: Severity) -> Vec<String> {
        let c = check(program, setup);
        let same = c.findings.iter().filter(|f| f.severity == severity);
        same.map(|f| f.message.clone()).collect()
    }

    fn past(program: &str, setup: &Setup) -> Vec<String> {
        let all = found(program, setup, Severity::Critical);
        let end = ". That is with the zero point and tool offsets as they are now.";
        all.iter().map(|m| m.replace(end, "")).collect()
    }

    // Reference: closed form: machine position = programmed + work offset + tool offset, X
    // programmed as a diameter under G7 (LinuxCNC documentation, "Coordinate Systems"). That
    // LinuxCNC refuses such a program on the same line: `intuigui-app/tests/readback_live.rs`.
    #[test]
    fn moves_past_the_limits() {
        let s = modulathe();
        let none: [&str; 0] = [];
        assert_eq!(past("G0 X134 Z280", &s), none);
        assert_eq!(past("G0 X134.001 Z280", &s), none, "within the tolerance");
        assert_eq!(
            past("G0 X40 Z5\nG0 X200", &s),
            ["Line 3 goes 33 mm past the upper X limit"]
        );
        // one finding per axis and side, the first line of each
        assert_eq!(
            past("G0 X-20 Z-130\nG0 X-30 Z300", &s),
            [
                "Line 2 goes 5 mm past the lower X limit",
                "Line 2 goes 10 mm past the lower Z limit",
                "Line 3 goes 20 mm past the upper Z limit",
            ]
        );
        // the zero point shifts them
        let shifted = Setup {
            zero: Zr::new(-100.0, 0.0),
            ..modulathe()
        };
        assert_eq!(
            past("G0 X40 Z-25", &shifted),
            ["Line 2 goes 5 mm past the lower Z limit"]
        );
        // half a circle of 10 mm radius from Z 275 to 275 bulges to Z 285
        assert_eq!(
            past("G0 X20 Z275\nG3 X60 Z275 I10 K0", &s),
            ["Line 3 goes 5 mm past the upper Z limit"]
        );
        // G53 is not shifted
        let shifted = Setup {
            zero: Zr::new(0.0, 20.0),
            ..modulathe()
        };
        assert_eq!(past("G0 X40 Z0\nG53 G0 X130", &shifted), none);
    }

    // Reference: LinuxCNC G-code reference, "G43 Tool Length Offset" (the offset of the tool in
    // use, from the tool table), "G49", and "M6" (the change itself applies no offset).
    #[test]
    fn tool_offsets_count_from_g43() {
        let none: [&str; 0] = [];
        let s = modulathe();
        assert_eq!(past("T2 M6\nG0 X120 Z0", &s), none);
        assert_eq!(
            past("T2 M6 G43\nG0 X120 Z-95", &s),
            [
                "Line 3 goes 3 mm past the upper X limit",
                "Line 3 goes 5 mm past the lower Z limit"
            ]
        );
        assert_eq!(past("T2 M6 G43\nG49\nG0 X120 Z-95", &s), none);
        // the offset in use at the start stays until the program changes it
        let set = Setup {
            tool: 2,
            tool_offset: Zr::new(-30.0, 10.0),
            ..modulathe()
        };
        assert_eq!(
            past("G0 X120 Z0", &set),
            ["Line 2 goes 3 mm past the upper X limit"]
        );
    }

    // Reference: LinuxCNC refuses a tool its table lacks (`readback_live.rs`); T0 is no tool.
    #[test]
    fn tools_the_table_lacks() {
        let s = modulathe();
        assert_eq!(
            found("T9 M6\nT0 M6\nT1 M6", &s, Severity::Critical),
            ["Line 2 calls T9, which is not in the machine's tool table."]
        );
        let unread = Setup { tools: None, ..s };
        assert_eq!(check("T9 M6", &unread).worst(), Some(Severity::Info));
    }

    // Reference: another work offset's values are not in the status, so nothing is claimed.
    #[test]
    fn another_work_offset_is_not_guessed() {
        let c = check("G55 G0 X200 Z0", &modulathe());
        assert_eq!(c.why_not(), None);
        assert!(c.findings[0].message.starts_with("Line 2 changes to G55"));
        assert!(check("G54 G0 X200 Z0", &modulathe()).why_not().is_some());
    }

    // Reference: IntuiCAM's readback (`intuicam_nc::check`), which reports the same three for
    // its own programs; the speeds are the sim's `[SPINDLE_0]` values.
    #[test]
    fn spindle_warnings() {
        let s = modulathe();
        let warned = |p: &str, s: &Setup| found(p, s, Severity::Quality);
        let still = "Line 3 moves at a feed while the spindle stands still.";
        assert_eq!(warned("G0 X20 Z2\nG1 Z-5", &s), [still]);
        let turns = Setup {
            spindle_turns: true,
            ..modulathe()
        };
        assert!(warned("G0 X20 Z2\nG1 Z-5", &turns).is_empty());
        // stopped by the program, by M5 or by a tool change (LinuxCNC, "M6")
        assert_eq!(warned("M5\nG0 X20 Z2\nG1 Z-5", &turns).len(), 1);
        assert_eq!(warned("T1 M6\nG0 X20 Z2\nG1 Z-5", &turns).len(), 1);
        assert_eq!(
            warned("G97 S5000 M3\nG0 X20 Z2", &s),
            ["Line 3 asks for 5000 rpm. This spindle turns at 2000 rpm at most."]
        );
        assert_eq!(warned("S1600 M4\nG0 X20 Z2", &s).len(), 1);
        assert!(warned("S1600 M3\nG0 X20 Z2", &s).is_empty());
        assert_eq!(warned("G96 S150 M3\nG0 X20 Z2", &s).len(), 1);
        assert!(warned("G96 D1800 S150 M3\nG0 X20 Z2", &s).is_empty());
    }

    // Reference: LinuxCNC documentation, "G-code overview": spaces and tabs in a block do not
    // count, and `;` outside parentheses starts a comment.
    #[test]
    fn words_may_run_together() {
        assert_eq!(spaced("N10G0X40 Z 5(a B); c D"), " N10 G0 X40 Z5(a B); c D");
        assert_eq!(spaced("#1=5\nG0X#1\r\no100 sub"), "#1=5\nG0X#1\r\no100 sub");
        let c = check("G0X40Z5\nG0X200", &modulathe());
        assert!(c.why_not().is_some_and(|w| w.starts_with("Line 3")));
    }

    // Reference: none outside; the rule of this module: what the reader does not know is said
    // and blocks nothing.
    #[test]
    fn a_program_it_cannot_read_is_said_and_may_run() {
        let c = Plain::read("G21 G18 G90 G7 G94\nG299 X3\nM30\n").check(&modulathe());
        assert_eq!(c.unread.as_deref(), Some("Line 2: G299 is not read."));
        assert_eq!(c.why_not(), None);
        assert_eq!(c.worst(), Some(Severity::Info));
    }
}

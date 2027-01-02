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
//! The program is read as the machine would run it from where it stands now, with the modes
//! in force, loops and subroutines included (`intuicam_nc::hand`, issue #151). What the reader
//! does not know (`G41`, `G71`, probing, a parameter an earlier program set) it refuses,
//! though the controller may run it. Such a program is reported as not checked, with the
//! line, and may start.
//!
//! A program IntuiCAM made is held against the machine's limits only ([`check_travel`]).
//!
//! A plain program says nothing about the bar. When the operator gives it ([`Setup::bar`]),
//! the tool is followed past the bar and the jaws ([`crate::crash`]), and running into them is
//! critical too: with its holder where IntuiCAM knows the tool, else its tip only. Slides and
//! the tailstock are not checked.

use std::sync::Arc;

use intuicam_geom::lathe::Zr;
use intuicam_job::{Finding, Severity, Source};
use intuicam_nc::limits::{arc_bounds, tool_envelopes};
use intuicam_nc::read::SpindleSpeed;
use intuicam_nc::{ByHand, Modes, Motion, MotionKind, NcProgram, Start, read_by_hand};
use intuigui_protocol::{
    Axis, AxisLimit, AxisValues, MachineStatus, ProgramState, SpindleDirection, ToolEntry,
    TopSpeed, WORK_OFFSETS,
};
use intuigui_words::tr;

use crate::crash::{self, Bar, Crash};
use crate::holder::Shape;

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
    /// Where the slides stand on the machine, mm, if the controller says.
    pub position: Option<Zr>,
    /// The modes in force, which count until the program sets its own.
    pub modes: Modes,
    /// The spindle turns.
    pub spindle_turns: bool,
    /// Every tool in the tool table with its offset, mm; `None` before the table was read.
    pub tools: Option<Vec<(u32, Zr)>>,
    /// The shapes of those tools that IntuiCAM knows.
    pub shapes: Arc<Vec<Shape>>,
    /// Radius of the lathe's chuck, mm, if it is known.
    pub chuck_radius: Option<f64>,
    /// The bar in the chuck, if the operator gave it.
    pub bar: Option<Bar>,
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
        self.position =
            (!s.machine_position.is_empty()).then(|| Zr::new(steady(machine.z), steady(machine.r)));
        self.modes = Modes::from_codes(s.active_codes.iter().map(String::as_str));
        self.spindle_turns = s
            .spindles
            .first()
            .is_some_and(|s| s.direction != SpindleDirection::Stopped);
    }

    /// The machine as the program finds it, for IntuiCAM's reader.
    fn start(&self) -> Start {
        // a controller that names no offset still says the one in use; `G54` is the first
        let work_offset = self.work_offset.unwrap_or(1);
        Start {
            modes: self.modes,
            position: self.position,
            work_offset: Some(work_offset),
            work_offsets: vec![(work_offset, self.zero)],
            tool: Some(self.tool),
            tool_offset: Some(self.tool_offset),
            tools: self.tools.clone(),
            homes: [None, None],
            spindle_turns: self.spindle_turns,
        }
    }

    /// Takes the controller's tool table.
    pub fn take_tools(&mut self, table: Option<&[ToolEntry]>) {
        self.tools = table.map(|t| {
            t.iter()
                .map(|e| (e.number, Zr::new(e.z_offset, e.x_offset)))
                .collect()
        });
        self.shapes = table.map(Shape::of_table).unwrap_or_default();
    }
}

/// How far a program was followed past the bar and the jaws.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Followed {
    /// Not at all.
    No,
    /// The tips of all tools, but not every holder.
    Tips,
    /// Every tool with its holder.
    Holders,
}

/// A program, to be held against the machine.
pub struct Plain {
    text: String,
}

/// What reading a plain program back found.
#[derive(Debug, Clone, PartialEq)]
pub struct Checked {
    /// Why the program could not be read, with the line.
    pub unread: Option<String>,
    /// Whether the tools were followed past the bar and the jaws.
    pub followed: Followed,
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
pub(crate) fn bounds(m: &Motion) -> (Zr, Zr) {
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
            action: None,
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
    /// Takes `text`, a LinuxCNC (RS274NGC) lathe program.
    #[must_use]
    pub fn new(text: &str) -> Plain {
        Plain { text: text.into() }
    }

    /// Reads the program as the machine would run it now, or says why that cannot be done.
    ///
    /// # Errors
    ///
    /// The line that is not understood, in words for the operator.
    pub fn read(&self, setup: &Setup) -> Result<ByHand, String> {
        read_by_hand(&self.text, &setup.start()).map_err(|e| {
            let what = crate::intuicam::say(e.message.trim_end_matches('.'));
            tr!("Line {}: {what}.", e.line)
        })
    }
}

/// Holds a plain program, as [`Plain::read`] gave it, against the machine.
#[must_use]
pub fn check(read: &Result<ByHand, String>, setup: &Setup) -> Checked {
    let mut found = Found::default();
    let unread = match read {
        Ok(p) => {
            missing_tools(&p.program, setup, &mut found);
            if setup.limits.is_empty() {
                let text = tr!(
                    "The machine does not say how far its axes may go, so the program was \
                            not checked for that."
                );
                found.say("no limits", Severity::Info, text.into());
            }
            travel(p, setup, &mut found);
            for m in &p.program.motions {
                spindle(m, setup.top_speed, &mut found);
            }
            None
        }
        Err(e) => Some(e.clone()),
    };
    let followed = match (read, &setup.bar) {
        (Ok(p), Some(bar)) => crashes(p, bar, setup, &mut found),
        _ => {
            found.say("collisions", Severity::Info, not_checked().into());
            Followed::No
        }
    };
    Checked {
        unread,
        followed,
        findings: found.worst_first(),
    }
}

/// Holds a program that IntuiCAM made against the machine (issue #150). IntuiCAM checks
/// that it fits the travel, but not where the zero point was set. Everything else is in its
/// job file.
#[must_use]
pub fn check_travel(read: &Result<ByHand, String>, setup: &Setup) -> Vec<Finding> {
    let mut found = Found::default();
    if let Ok(p) = read {
        travel(p, setup, &mut found);
    }
    found.worst_first()
}

/// Whether the machine can go everywhere the program does.
fn travel(p: &ByHand, setup: &Setup, found: &mut Found) {
    if setup.limits.is_empty() {
        return;
    }
    for (line, n) in &p.unknown_offsets {
        let name = WORK_OFFSETS[usize::from(*n) - 1];
        let text = tr!(
            "Line {} changes to {name}, which is not in use now. The moves \
             after it were not checked against the machine's limits.",
            line
        );
        found.say(name, Severity::Info, text);
    }
    // in the order of their lines, whole moves and those known in one axis only
    let mut spans: Vec<(usize, Span)> = Vec::new();
    for (m, shift) in p.program.motions.iter().zip(&p.shifts) {
        if let Some(s) = shift {
            let (lo, hi) = bounds(m);
            let span = [
                Some((lo.z + s.z, hi.z + s.z)),
                Some((lo.r + s.r, hi.r + s.r)),
            ];
            spans.push((m.line, span));
        }
    }
    for l in &p.loose {
        if let Some(s) = l.shift {
            let at = |v: Option<f64>, s: f64| v.map(|v| (v + s, v + s));
            spans.push((l.line, [at(l.z, s.z), at(l.r, s.r)]));
        }
    }
    spans.sort_by_key(|(line, _)| *line);
    for (line, span) in spans {
        limits(line, span, &setup.limits, found);
    }
}

/// Whether a tool runs into the jaws or the bar.
fn crashes(p: &ByHand, bar: &Bar, setup: &Setup, found: &mut Found) -> Followed {
    let followed = crash::follow(p, bar, setup);
    for c in &followed.crashes {
        let (kind, text) = match c {
            Crash::Jaws { line, behind } => (
                "jaws",
                tr!(
                    "Line {line} takes the tool {} mm behind the front of the jaws.",
                    mm((behind * 100.0).round() / 100.0)
                ),
            ),
            Crash::Bar { line, at } => (
                "bar",
                tr!(
                    "Line {line} goes into the bar at rapid, near X {:.0} Z {:.0}.",
                    2.0 * at.r,
                    at.z.round() + 0.0
                ),
            ),
            Crash::HolderJaws { line, tool, behind } => (
                "holder in the jaws",
                tr!(
                    "Line {line}: the holder of T{tool} reaches {:.1} mm behind the front of \
                     the jaws.",
                    behind
                ),
            ),
            Crash::HolderBar { line, tool, at } => (
                "holder in the bar",
                tr!(
                    "Line {line}: the holder of T{tool} touches the bar, near X {:.0} Z {:.0}.",
                    2.0 * at.r,
                    at.z.round() + 0.0
                ),
            ),
        };
        found.say(kind, Severity::Critical, text);
    }
    if let Some(line) = followed.until {
        let text = tr!(
            "From line {line} the zero is another one, so moves after it were not checked \
             against the bar and the jaws."
        );
        found.say("other zero", Severity::Quality, text);
    }
    let (text, done) = if followed.tip_only.is_empty() {
        let text = tr!(
            "The tools were checked with their holders against the bar and the jaws. The \
             slide, the tailstock and the other tools in the turret were not."
        );
        (text.to_string(), Followed::Holders)
    } else {
        let names: Vec<String> = followed.tip_only.iter().map(|t| format!("T{t}")).collect();
        let text = tr!(
            "Only the tip was checked against the bar and the jaws for {}: IntuiCAM's tool \
             sets do not have it under the name in the tool table. The slide and the \
             tailstock were not checked.",
            names.join(", ")
        );
        (text, Followed::Tips)
    };
    found.say("collisions", Severity::Info, text);
    done
}

/// Least and greatest machine position of a move in Z and X, where known.
type Span = [Option<(f64, f64)>; 2];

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

/// Whether a move stays within the machine's limits.
fn limits(line: usize, [z, x]: Span, limits: &[AxisLimit], found: &mut Found) {
    for l in limits {
        let span = match l.axis {
            Axis::X => x,
            Axis::Z => z,
            _ => None,
        };
        let Some(span) = span else { continue };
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
                        "Check the zero point: line {} goes {} mm past the {side} {axis} limit. \
                         That is with the zero point and tool offsets as they are now.",
                        line,
                        mm(past)
                    ),
                );
            }
        }
    }
}

/// Whether the spindle turns when the motion cuts, and not faster than it can.
fn spindle(m: &Motion, top: Option<TopSpeed>, found: &mut Found) {
    let line = m.line;
    if !m.spindle.running {
        if !matches!(m.kind, MotionKind::Rapid) && m.from != m.to {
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

    fn read_and_check(program: &str, setup: &Setup) -> Checked {
        super::check(&Plain::new(program).read(setup), setup)
    }

    fn check(program: &str, setup: &Setup) -> Checked {
        let c = read_and_check(&format!("{HEAD}{program}\nM30\n"), setup);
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
        let start = "Check the zero point: line";
        let short = |m: &String| m.replace(end, "").replace(start, "Line");
        all.iter().map(short).collect()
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
        let c = check("G0X40Z5\nG0X200", &modulathe());
        assert!(c.why_not().is_some_and(|w| w.contains("line 3 goes")));
    }

    // Reference: none outside; the rule of this module: what the reader does not know is said
    // and blocks nothing.
    #[test]
    fn a_program_it_cannot_read_is_said_and_may_run() {
        let c = read_and_check("G21 G18 G90 G7 G94\nG299 X3\nM30\n", &modulathe());
        assert_eq!(c.unread.as_deref(), Some("Line 2: G299 is not read."));
        assert_eq!(c.why_not(), None);
        assert_eq!(c.worst(), Some(Severity::Info));
    }

    // Reference: LinuxCNC G-code reference ("G43", "G91", "G20", "G28") and "O codes"; closed
    // form as above. That LinuxCNC stops on the same lines: `readback_live.rs`.
    #[test]
    fn more_kinds_of_programs_are_held_against_the_limits() {
        let s = modulathe();
        assert_eq!(
            past("T2 M6 G43 H2\nG0 X120 Z0", &s),
            ["Line 3 goes 3 mm past the upper X limit"]
        );
        assert_eq!(
            past("G0 X40 Z0\nG91\no1 repeat [4]\nG0 X30\no1 endrepeat", &s),
            ["Line 5 goes 13 mm past the upper X limit"]
        );
        assert_eq!(
            past("G20 G0 X1 Z0\nX6", &s),
            ["Line 3 goes 9.2 mm past the upper X limit"]
        );
        // the first move after a tool change gives one axis: it counts for that one
        assert_eq!(
            past("T1 M6 G43\nG0 X140\nZ5", &s),
            ["Line 3 goes 3 mm past the upper X limit"]
        );
        // where G28 goes is the machine's affair
        assert!(past("G0 X40 Z0\nG28\nX20 Z5", &s).is_empty());
    }

    // Reference: as above; the modes at the start are the machine's, from its status.
    #[test]
    fn a_program_starts_from_the_machine_as_it_is() {
        let s = Setup {
            modes: Modes::from_codes(["G18", "G21", "G91", "G7", "G94"]),
            position: Some(Zr::new(270.0, 20.0)),
            ..modulathe()
        };
        let c = read_and_check("G0 Z15\nM30\n", &s);
        assert!(c.why_not().is_some_and(|w| {
            w.starts_with("Check the zero point: line 1 goes 5 mm past the upper Z")
        }));
        let c = read_and_check("G0 Z15\nM30\n", &modulathe());
        assert!(c.unread.is_some(), "no modes known: not guessed");
    }

    // Reference: closed form as above; a program IntuiCAM made has the rest in its job file.
    #[test]
    fn programs_with_a_job_file_are_held_against_the_travel_only() {
        let text = format!("{HEAD}T9 M6\nG0 X40 Z5\nG1 Z-25\nM30\n");
        let checked = |s: &Setup| super::check_travel(&Plain::new(&text).read(s), s);
        assert_eq!(checked(&modulathe()), []);
        let shifted = Setup {
            zero: Zr::new(-100.0, 0.0),
            ..modulathe()
        };
        let found = checked(&shifted);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].severity, Severity::Critical);
        assert!(
            found[0]
                .message
                .starts_with("Check the zero point: line 4 goes 5 mm past the lower Z")
        );
    }
}

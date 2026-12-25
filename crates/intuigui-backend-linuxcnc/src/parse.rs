//! Parsing of `linuxcncrsh` and `halcmd` replies.
//!
//! Formats from `linuxcncrsh(1)` and `halcmd(1)` and, where the documentation does not
//! give them, from observing the running programs (`docs/bridge/linuxcnc-observed.md`).
//! Pure functions, no I/O, so they are tested without LinuxCNC.

use intuigui_protocol::{
    Axis, AxisValues, Lid, MachineState, OperatingMode, ProgramState, SpindleDirection,
};

/// The axis order of `linuxcncrsh` position replies: nine values, `X Y Z A B C U V W`
/// (observed: `ABS_ACT_POS` always carries nine numbers).
pub const RSH_AXIS_ORDER: [Axis; 9] = Axis::ALL;

/// Split a `get` reply into its values, checking that it starts with the expected name.
///
/// `ABS_ACT_POS 1.0 2.0` with name `abs_act_pos` gives `["1.0", "2.0"]`. The reply name
/// is upper case (observed); the comparison ignores case.
pub fn reply_values<'a>(reply: &'a str, name: &str) -> Option<Vec<&'a str>> {
    let mut words = reply.split_whitespace();
    let head = words.next()?;
    if !head.eq_ignore_ascii_case(name) {
        return None;
    }
    Some(words.collect())
}

/// The rest of a reply after its name, as one string (for paths and messages, which may
/// contain spaces): `PROGRAM /a b.ngc` gives `/a b.ngc`.
pub fn reply_text<'a>(reply: &'a str, name: &str) -> Option<&'a str> {
    let trimmed = reply.trim_start();
    let (head, rest) = trimmed.split_once(' ').unwrap_or((trimmed, ""));
    head.eq_ignore_ascii_case(name).then_some(rest.trim())
}

/// Nine position values, in [`RSH_AXIS_ORDER`], kept only for the configured axes.
pub fn positions(values: &[&str], axes: &[Axis]) -> Option<AxisValues> {
    if values.len() < RSH_AXIS_ORDER.len() {
        return None;
    }
    let mut out = Vec::with_capacity(axes.len());
    for (i, axis) in RSH_AXIS_ORDER.iter().enumerate() {
        if axes.contains(axis) {
            out.push((*axis, values[i].parse().ok()?));
        }
    }
    Some(out)
}

/// `ON` / `OFF` (documented values; `YES` / `NO` as observed for homing).
pub fn on_off(word: &str) -> Option<bool> {
    match word.to_ascii_uppercase().as_str() {
        "ON" | "YES" | "TRUE" | "1" => Some(true),
        "OFF" | "NO" | "FALSE" | "0" => Some(false),
        _ => None,
    }
}

/// Machine state from `get estop` (`ESTOP ON|OFF`) and `get machine` (`MACHINE ON|OFF`).
pub fn machine_state(estop_on: bool, machine_on: bool) -> MachineState {
    if estop_on {
        MachineState::EmergencyStop
    } else if machine_on {
        MachineState::On
    } else {
        MachineState::Off
    }
}

/// `lid.state` of the Intui lathe's lid component, as the README of `linuxcnc-lathe-sim`
/// lists it. With the stop button pressed (6) the state says nothing about the lid itself.
pub fn lid(state: f64, shut: bool) -> Option<Lid> {
    #[allow(clippy::cast_possible_truncation)]
    Some(match state as i64 {
        0 => Lid::Locked,
        1 => Lid::WaitsForStandstill,
        2 => Lid::Unlocked,
        3 => Lid::Open,
        4 => Lid::TestNeeded,
        5 => Lid::Fault,
        6 if shut => Lid::Locked,
        6 => Lid::Open,
        7 => Lid::CameOpen,
        _ => return None,
    })
}

/// `MODE MANUAL|AUTO|MDI` (`linuxcncrsh(1)`, `set mode`).
pub fn mode(word: &str) -> Option<OperatingMode> {
    match word.to_ascii_uppercase().as_str() {
        "MANUAL" => Some(OperatingMode::Manual),
        "AUTO" => Some(OperatingMode::Automatic),
        "MDI" => Some(OperatingMode::ManualDataInput),
        _ => None,
    }
}

/// The `set mode` word for a mode.
pub fn mode_word(mode: OperatingMode) -> &'static str {
    match mode {
        OperatingMode::Manual => "manual",
        OperatingMode::Automatic => "auto",
        OperatingMode::ManualDataInput => "mdi",
    }
}

/// `PROGRAM_STATUS IDLE|RUNNING|PAUSED` (`linuxcncrsh(1)`, `get program_status`).
pub fn program_state(word: &str) -> Option<ProgramState> {
    match word.to_ascii_uppercase().as_str() {
        "IDLE" => Some(ProgramState::Idle),
        "RUNNING" => Some(ProgramState::Running),
        "PAUSED" => Some(ProgramState::Paused),
        _ => None,
    }
}

/// `SPINDLE <n> FORWARD|REVERSE|OFF` (observed; `set spindle` documents the words).
pub fn spindle_direction(word: &str) -> Option<SpindleDirection> {
    match word.to_ascii_uppercase().as_str() {
        "OFF" => Some(SpindleDirection::Stopped),
        "FORWARD" => Some(SpindleDirection::Clockwise),
        "REVERSE" => Some(SpindleDirection::CounterClockwise),
        _ => None,
    }
}

/// Axes from the ini's `[TRAJ]COORDINATES`, as `get ini` returns it:
/// `INI [TRAJ]COORDINATES=X Z` (observed). Letters may repeat on gantries; each axis is
/// kept once, in ISO 841 order.
pub fn coordinates(reply: &str) -> Option<Vec<Axis>> {
    let (_, value) = reply.split_once('=')?;
    let mut axes: Vec<Axis> = value
        .chars()
        .filter(|c| c.is_ascii_alphabetic())
        .filter_map(Axis::from_letter)
        .collect();
    axes.sort();
    axes.dedup();
    (!axes.is_empty()).then_some(axes)
}

/// Joint letters in `[TRAJ]COORDINATES` order, for mapping per-joint replies
/// (`JOINT_HOMED YES NO`) to axes. Valid for identity kinematics (`trivkins`), where
/// joint `n` drives the `n`-th coordinate letter (LinuxCNC Integrator Manual, kinematics).
pub fn joint_axes(reply: &str) -> Option<Vec<Axis>> {
    let (_, value) = reply.split_once('=')?;
    let axes: Vec<Axis> = value
        .chars()
        .filter(|c| c.is_ascii_alphabetic())
        .filter_map(Axis::from_letter)
        .collect();
    (!axes.is_empty()).then_some(axes)
}

/// The error text of a failed request: the `error: <reason>` line (observed), if any.
pub fn error_line(line: &str) -> Option<&str> {
    line.strip_prefix("error:").map(str::trim)
}

/// Whether a line is a negative acknowledgement: `GET NAK`, `SET MDI NAK` (observed).
pub fn is_nak(line: &str) -> bool {
    line.trim_end().ends_with("NAK")
}

/// Whether a line is a positive acknowledgement of a `set` in verbose mode:
/// `SET MODE ACK` (`linuxcncrsh(1)`, `set verbose`).
pub fn is_ack(line: &str) -> bool {
    line.trim_end().ends_with("ACK")
}

/// LinuxCNC's tool table file, as its documentation describes the format ("Tool
/// Compensation", "Tool Table Format"): one tool per line, words of a letter and a number
/// separated by spaces, a remark after `;`. `T` is the tool number (a line without one is
/// skipped, and the first line of a number is the one used), `P` the pocket, `X` and `Z`
/// the offsets, `D` the tool diameter (the nose diameter on a lathe) and `Q` the lathe
/// orientation. Lines that begin with `;` are comments. Lengths in machine units.
pub fn tool_table(text: &str) -> Vec<intuigui_protocol::ToolEntry> {
    let mut out: Vec<intuigui_protocol::ToolEntry> = Vec::new();
    for line in text.lines() {
        let (words, comment) = match line.split_once(';') {
            Some((w, c)) => (w, c.trim()),
            None => (line, ""),
        };
        let mut number = None;
        let mut entry = intuigui_protocol::ToolEntry {
            number: 0,
            pocket: None,
            x_offset: 0.0,
            z_offset: 0.0,
            // not in LinuxCNC's table, see `crate::wear`
            x_wear: 0.0,
            z_wear: 0.0,
            nose_radius: 0.0,
            // LinuxCNC leaves out `Q0` when it writes the file and reads a line without Q as 0
            // (observed against `linuxcnc.stat.tool_table`, `tests/tool_table.rs`).
            orientation: Some(0),
            comment: comment.to_string(),
        };
        for w in words.split_whitespace() {
            let mut chars = w.chars();
            let Some(letter) = chars.next() else { continue };
            let value = chars.as_str();
            match letter.to_ascii_uppercase() {
                'T' => number = value.parse::<u32>().ok(),
                'P' => entry.pocket = value.parse().ok(),
                'X' => entry.x_offset = value.parse().unwrap_or(0.0),
                'Z' => entry.z_offset = value.parse().unwrap_or(0.0),
                'D' => entry.nose_radius = value.parse::<f64>().map_or(0.0, |d| d.abs() / 2.0),
                'Q' => entry.orientation = value.parse().ok(),
                _ => {}
            }
        }
        let Some(n) = number else { continue };
        if out.iter().any(|t| t.number == n) {
            continue;
        }
        entry.number = n;
        out.push(entry);
    }
    out
}

/// The number a line of the tool table file is for.
fn tool_line(line: &str) -> Option<u32> {
    let words = line.split(';').next().unwrap_or_default();
    words
        .split_whitespace()
        .filter_map(|w| w.strip_prefix(['T', 't']))
        .find_map(|n| n.parse().ok())
}

/// The table file with a line for a new tool at its end.
pub fn with_tool(text: &str, number: u32, name: &str) -> String {
    let end = if text.is_empty() || text.ends_with('\n') {
        ""
    } else {
        "\n"
    };
    format!("{text}{end}T{number} P{number} ;{name}\n")
}

/// The table file without a tool.
pub fn without_tool(text: &str, number: u32) -> String {
    text.split_inclusive('\n')
        .filter(|l| tool_line(l) != Some(number))
        .collect()
}

/// The table file with other names for some tools; everything else stays as it is.
pub fn with_names(text: &str, name: impl Fn(u32) -> Option<String>) -> String {
    text.split_inclusive('\n')
        .map(|line| match tool_line(line).and_then(&name) {
            Some(name) => {
                let words = line.split(';').next().unwrap_or_default().trim_end();
                format!("{words} ;{name}\n")
            }
            None => line.to_string(),
        })
        .collect()
}

/// Bytes of a tool's name LinuxCNC keeps when it writes the table (observed, issue #101).
const NAME_KEPT: usize = 39;

/// Whether `now` is what LinuxCNC leaves of `full` when it writes the table. The cut can fall
/// inside a letter such as `ü`, and `;` and spaces before the name count too.
pub fn is_cut(now: &str, full: &str) -> bool {
    let now = now.trim_end_matches(char::REPLACEMENT_CHARACTER).trim_end();
    now.len() < full.len()
        && full.starts_with(now)
        && full.len() > NAME_KEPT - 3
        && now.len() + 6 >= NAME_KEPT
}

/// How lengths are written in a `G10` block under the active modes (LinuxCNC G-code
/// reference, "G20, G21 Units" and "G7 Lathe Diameter Mode").
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LengthWords {
    diameter: bool,
    inch: bool,
}

impl LengthWords {
    /// From the words of `get program_codes`.
    pub fn from_codes(codes: &[String]) -> LengthWords {
        let on = |code: &str| codes.iter().any(|c| c.eq_ignore_ascii_case(code));
        LengthWords {
            diameter: on("G7"),
            inch: on("G20"),
        }
    }

    /// The active unit in millimetres.
    pub fn unit_mm(self) -> f64 {
        if self.inch { 25.4 } else { 1.0 }
    }

    /// A length of `mm`, in the active unit. Written to 0.1 nm or finer, so that the six
    /// decimals of the tool table file are kept.
    pub fn length(self, mm: f64) -> String {
        if self.inch {
            format!("{:.8}", mm / self.unit_mm())
        } else {
            format!("{mm:.7}")
        }
    }

    /// An axis word for `mm`; `X` is given as a radius and written as a diameter in `G7`.
    pub fn word(self, axis: Axis, mm: f64) -> String {
        let twice = self.diameter && axis == Axis::X;
        let mm = if twice { 2.0 * mm } else { mm };
        format!("{}{}", axis.letter(), self.length(mm))
    }
}

/// The `linuxcncrsh` options IntuiGUI needs to connect (`linuxcncrsh(1)`, "Options").
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RshOption {
    /// `-p`, `--port`.
    Port,
    /// `-w`, `--connectpw`.
    ConnectPassword,
    /// `-e`, `--enablepw`.
    EnablePassword,
}

/// The options an INI file's `[DISPLAY] DISPLAY = program …` gives to `program`; `None`
/// when `DISPLAY` starts something else. INI format as in LinuxCNC's manual, "INI
/// Configuration" (sections, `NAME = value`, comment lines with `#` or `;`); options as
/// `-w X`, `-wX`, `--connectpw X` or `--connectpw=X` (POSIX and GNU option syntax), up to `--`.
pub fn display_options(ini: &str, program: &str) -> Option<Vec<(RshOption, String)>> {
    let mut section = "";
    let display = ini.lines().map(str::trim).find_map(|line| {
        if let Some(name) = line.strip_prefix('[') {
            section = name.split(']').next().unwrap_or_default().trim();
            return None;
        }
        let (name, value) = line.split_once('=')?;
        (section == "DISPLAY" && name.trim() == "DISPLAY").then(|| value.trim())
    })?;
    let mut words = display.split_whitespace();
    if words.next()?.rsplit('/').next() != Some(program) {
        return None;
    }
    let mut out = Vec::new();
    while let Some(word) = words.next().filter(|w| *w != "--") {
        for (option, short, long) in [
            (RshOption::Port, "-p", "--port"),
            (RshOption::ConnectPassword, "-w", "--connectpw"),
            (RshOption::EnablePassword, "-e", "--enablepw"),
        ] {
            let value = if word == short || word == long {
                words.next()
            } else if let Some(rest) = word.strip_prefix(long) {
                rest.strip_prefix('=')
            } else if word.starts_with("--") {
                None
            } else {
                word.strip_prefix(short)
            };
            if let Some(v) = value {
                out.push((option, v.to_string()));
                break;
            }
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    // Reference for every test here: replies recorded from LinuxCNC 2.10 (commit
    // f6d2c4e) in docs/bridge/linuxcnc-observed.md, and the value lists documented in
    // linuxcncrsh(1). Expected values are those replies, not output of this code.

    #[test]
    fn positions_take_the_configured_axes_from_nine_values() {
        let reply = "ABS_ACT_POS 10.000000 0.000000 -5.000000 0.000000 0.000000 0.000000 0.000000 0.000000 0.000000";
        let v = reply_values(reply, "abs_act_pos").unwrap_or_default();
        assert_eq!(
            positions(&v, &[Axis::X, Axis::Z]),
            Some(vec![(Axis::X, 10.0), (Axis::Z, -5.0)])
        );
        assert_eq!(positions(&v[..3], &[Axis::X]), None);
    }

    #[test]
    fn state_words() {
        assert_eq!(
            reply_values("ESTOP ON", "estop"),
            Some(vec!["ON"]),
            "reply name checked"
        );
        assert_eq!(reply_values("MACHINE ON", "estop"), None);
        assert_eq!(machine_state(true, false), MachineState::EmergencyStop);
        assert_eq!(machine_state(false, false), MachineState::Off);
        assert_eq!(machine_state(false, true), MachineState::On);
        assert_eq!(mode("MDI"), Some(OperatingMode::ManualDataInput));
        assert_eq!(mode("AUTO"), Some(OperatingMode::Automatic));
        assert_eq!(program_state("PAUSED"), Some(ProgramState::Paused));
        assert_eq!(
            spindle_direction("FORWARD"),
            Some(SpindleDirection::Clockwise)
        );
        assert_eq!(on_off("YES"), Some(true));
        assert_eq!(on_off("NO"), Some(false));
    }

    // Reference: the format as LinuxCNC documents it ("Tool Table Format"), read back with
    // the documented reader below; the cut names are LinuxCNC's own (observed, issue #101).
    #[test]
    fn tools_are_added_removed_and_renamed() {
        let text = "; my tools\nT1 P1 X1.5 D0.8 Q2 ;first\nT12 P2 Z3 ;second";
        let more = with_tool(text, 7, "third");
        assert!(more.starts_with(text));
        let names = |t: &str| -> Vec<(u32, String)> {
            tool_table(t)
                .into_iter()
                .map(|t| (t.number, t.comment))
                .collect()
        };
        let named = |n: u32, s: &str| (n, s.to_string());
        let (first, second) = (named(1, "first"), named(12, "second"));
        assert_eq!(
            names(&more),
            [first.clone(), second.clone(), named(7, "third")]
        );
        assert_eq!(
            names(&without_tool(&more, 1)),
            [second.clone(), named(7, "third")]
        );
        assert_eq!(without_tool(&more, 2), more);
        let other = with_names(&more, |n| (n == 1).then(|| "x ; y".into()));
        assert_eq!(
            names(&other),
            [named(1, "x ; y"), second, named(7, "third")]
        );
        assert_eq!(tool_table(&other)[0].x_offset, 1.5);

        let full = "SCLCR1212-06 right, turning, facing, chamfering";
        assert!(is_cut("SCLCR1212-06 right, turning, facing, ch", full));
        assert!(!is_cut(full, full));
        assert!(!is_cut("SCLCR1212-06 right", full), "renamed by hand");
        let umlaut = format!("{}ü and more", "n".repeat(38));
        let cut = String::from_utf8_lossy(&umlaut.as_bytes()[..39]).to_string();
        assert!(is_cut(&cut, &umlaut));
    }

    // Reference: LinuxCNC documentation, "Tool Compensation", "Tool Table Format" (the
    // table, the rules for comment lines, duplicate numbers and lines without T), and the
    // sim's own tool.tbl line for T1 (`configs/modulathe_v2/tool.tbl` at f45808c).
    #[test]
    fn tool_table_as_documented() {
        let text = "; a comment line\n\
            T1 P1 D0.800000 I+95.000000 J+15.000000 Q2 ; OD Rougher (CNMG 120408)\n\
              ; indented comment\n\
            T2 P5 X0.5 Y0 Z-1.25 A0 B0 C0 U0 V0 W0 D0 I0 J0 Q0 ;rem\n\
            P7 D1 ; no tool number\n\
            T1 P9 D3 ; same number again\n\
            T3\n";
        let t = tool_table(text);
        assert_eq!(t.iter().map(|e| e.number).collect::<Vec<_>>(), [1, 2, 3]);
        assert_eq!(t[0].pocket, Some(1));
        assert!((t[0].nose_radius - 0.4).abs() < 1e-12);
        assert_eq!(t[0].orientation, Some(2));
        assert_eq!(t[0].comment, "OD Rougher (CNMG 120408)");
        assert_eq!((t[1].x_offset, t[1].z_offset), (0.5, -1.25));
        assert_eq!(t[1].pocket, Some(5));
        assert_eq!(t[1].orientation, Some(0));
        assert_eq!(t[1].comment, "rem");
        assert_eq!((t[2].pocket, t[2].orientation), (None, Some(0)));
    }

    // Reference: LinuxCNC G-code reference, "G7 Lathe Diameter Mode" (X is a diameter) and
    // "G20, G21 Units" (1 in = 25.4 mm); that `G10` follows both is checked on LinuxCNC in
    // `tests/conformance_reference.rs`.
    #[test]
    fn lengths_follow_the_active_modes() {
        let words = |codes: &str| {
            let v: Vec<String> = codes.split(' ').map(str::to_string).collect();
            LengthWords::from_codes(&v)
        };
        let mm = words("G80 G18 G21 G7 G54");
        assert_eq!(mm.word(Axis::X, 12.5), "X25.0000000");
        assert_eq!(mm.word(Axis::Z, -1.0), "Z-1.0000000");
        assert_eq!(words("G21 G8").word(Axis::X, 12.5), "X12.5000000");
        assert_eq!(words("G20 G7").word(Axis::X, 12.7), "X1.00000000");
        assert_eq!(words("G20 G7").length(25.4), "1.00000000");
    }

    #[test]
    fn coordinates_from_get_ini() {
        assert_eq!(
            coordinates("INI [TRAJ]COORDINATES=X Z"),
            Some(vec![Axis::X, Axis::Z])
        );
        assert_eq!(
            joint_axes("INI [TRAJ]COORDINATES=X Z"),
            Some(vec![Axis::X, Axis::Z])
        );
    }

    #[test]
    fn texts_and_acknowledgements() {
        assert_eq!(
            reply_text("PROGRAM /tmp/a b.ngc", "program"),
            Some("/tmp/a b.ngc")
        );
        assert_eq!(
            reply_text("OPERATOR_DISPLAY hello operator", "operator_display"),
            Some("hello operator")
        );
        assert_eq!(
            error_line("error: Connection must be enabled for SET MACHINE"),
            Some("Connection must be enabled for SET MACHINE")
        );
        assert!(is_nak("SET MDI NAK") && is_nak("GET NAK"));
        assert!(is_ack("SET MODE ACK") && !is_ack("SET MODE NAK"));
    }

    // Reference: `linuxcncrsh(1)`, "Options", and the option forms of getopt_long(3); that
    // LinuxCNC accepts them this way is checked in `tests/network.rs`.
    #[test]
    fn display_options_in_every_form() {
        use RshOption::{ConnectPassword, EnablePassword, Port};
        let read = |display: &str| {
            display_options(
                &format!("[EMC]\nDISPLAY = no\n[DISPLAY]\n# DISPLAY = axis\nDISPLAY = {display}\n"),
                "linuxcncrsh",
            )
        };
        let both = Some(vec![
            (ConnectPassword, "one".to_string()),
            (EnablePassword, "two".to_string()),
        ]);
        assert_eq!(read("linuxcncrsh --connectpw one --enablepw two"), both);
        assert_eq!(read("linuxcncrsh --connectpw=one --enablepw=two"), both);
        assert_eq!(read("/usr/bin/linuxcncrsh -q -w one -etwo -- -p 1"), both);
        assert_eq!(
            read("linuxcncrsh -p 5010"),
            Some(vec![(Port, "5010".to_string())])
        );
        assert_eq!(read("linuxcncrsh"), Some(Vec::new()));
        assert_eq!(read("axis"), None);
    }
}

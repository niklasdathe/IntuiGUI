//! Parsing of `linuxcncrsh` and `halcmd` replies.
//!
//! Formats from `linuxcncrsh(1)` and `halcmd(1)` and, where the documentation does not
//! give them, from observing the running programs (`docs/bridge/linuxcnc-observed.md`).
//! Pure functions, no I/O, so they are tested without LinuxCNC.

use intuigui_protocol::{
    Axis, AxisValues, MachineState, OperatingMode, ProgramState, SpindleDirection,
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
}

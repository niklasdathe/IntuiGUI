//! How far a program is, from the line the controller reports and IntuiCAM's estimate of
//! how long each move takes.

use intuicam_nc::timing::estimate_cycle_time;
use intuicam_nc::{Dialect, NcProgram};
use intuicam_tooling::MachineProfile;
use intuigui_words::tr;

use crate::backplot::strip_semicolon_comments;

/// The planned time of a program, line by line.
#[derive(Debug, Clone, PartialEq)]
pub struct Plan {
    /// (line, planned seconds before that line's moves begin), lines rising.
    begins: Vec<(usize, f64)>,
    total: f64,
}

/// How far a program is.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Progress {
    /// Share of the planned time of motion that is over, 0 to 1.
    pub share: f64,
    /// Planned time of motion still to come, seconds, at 100 % feed.
    pub left_s: f64,
}

impl Plan {
    /// The plan for `text` on the machine the controller names. `None` for a machine whose
    /// speeds are not known, a program that cannot be read or does not move, and one that
    /// goes back to earlier lines (loops, subprograms): there the line does not say how far
    /// it is.
    pub fn new(text: &str, machine: Option<&str>) -> Option<Plan> {
        let profile = [
            MachineProfile::intui_lathe(),
            MachineProfile::modulathe_v2(),
        ]
        .into_iter()
        .find(|p| Some(p.name.as_str()) == machine)?;
        let program: NcProgram =
            intuicam_nc::read(&strip_semicolon_comments(text), Dialect::LinuxCnc).ok()?;
        let mut begins: Vec<(usize, f64)> = Vec::new();
        let mut total = 0.0;
        for s in &estimate_cycle_time(&program, &profile).segments {
            match begins.last() {
                Some((line, _)) if *line > s.line => return None,
                Some((line, _)) if *line == s.line => {}
                _ => begins.push((s.line, total)),
            }
            total += s.time_s;
        }
        (total > 0.0 && total.is_finite()).then_some(Plan { begins, total })
    }

    /// How far the program is when the controller is at `line`: the moves of the lines
    /// before it are over, its own are not counted.
    pub fn at(&self, line: u32) -> Progress {
        let line = line as usize;
        let done = self
            .begins
            .iter()
            .find(|(l, _)| *l >= line)
            .map_or(self.total, |(_, t)| *t);
        Progress {
            share: done / self.total,
            left_s: self.total - done,
        }
    }
}

/// A time to go in words: `under a minute`, `about 12 min`, `about 1 h 5 min`.
pub fn about(seconds: f64) -> String {
    let minutes = (seconds / 60.0).round() as u64;
    match minutes {
        0 => tr!("under a minute").into(),
        1..60 => tr!("about {minutes} min"),
        _ => tr!("about {} h {} min", minutes / 60, minutes % 60),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MODULATHE: Option<&str> = Some("ModuLathe v2");

    // Reference: closed form, t = s / v: three cuts of 60, 20 and 20 mm at 60 mm/min take
    // 60, 20 and 20 s. Speeding up and slowing down adds v / a, under 0.1 s a move here,
    // and the rapid to the start is short.
    #[test]
    fn progress_is_the_share_of_the_planned_time() {
        let text = "G18 G21 G90 G94 G8\nG0 X10 Z0\nF60\nG1 Z-60\nG1 X30\nG1 Z-80\nM2\n";
        let plan = Plan::new(text, MODULATHE).unwrap_or_else(|| panic!("no plan"));
        assert!(plan.at(4).share < 0.02, "{:?}", plan.at(4));
        for (line, share, left) in [(5, 0.6, 40.0), (6, 0.8, 20.0), (7, 1.0, 0.0)] {
            let p = plan.at(line);
            assert!((p.share - share).abs() < 0.02, "line {line}: {p:?}");
            assert!((p.left_s - left).abs() < 0.5, "line {line}: {p:?}");
        }
    }

    // No outside reference: what is not known is not guessed.
    #[test]
    fn no_progress_without_a_known_machine_or_program() {
        let text = "G18 G21 G90 G94 G8\nG0 X10 Z0\nG1 Z-10 F60\nM2\n";
        assert!(Plan::new(text, MODULATHE).is_some());
        assert_eq!(Plan::new(text, None), None);
        assert_eq!(Plan::new(text, Some("Bench CNC lathe")), None);
        assert_eq!(Plan::new("G1 Z(", MODULATHE), None);
        assert_eq!(Plan::new("M2\n", MODULATHE), None);
    }

    // No outside reference: wording.
    #[test]
    fn times_are_rounded_to_minutes() {
        assert_eq!(about(20.0), "under a minute");
        assert_eq!(about(100.0), "about 2 min");
        assert_eq!(about(3900.0), "about 1 h 5 min");
    }
}

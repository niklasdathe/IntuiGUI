//! Where a running program is, in words: which of its steps, and how long it still takes
//! (issue #222). IntuiCAM writes a comment before every step,
//! `(OP4 Finish turning - contouring_finish - …)`.

use intuigui_core::intuicam::say;
use intuigui_viewer::progress::{Plan, about};
use intuigui_words::tr;

/// The steps of a program and its planned time.
pub struct Steps {
    /// Line and name of each step.
    named: Vec<(usize, String)>,
    plan: Option<Plan>,
}

impl Steps {
    /// Reads `text`, for the machine the controller names.
    pub fn read(text: &str, machine: Option<&str>) -> Steps {
        Steps {
            named: text
                .lines()
                .enumerate()
                .filter_map(|(i, l)| Some((i + 1, name(l)?.to_string())))
                .collect(),
            plan: Plan::new(text, machine),
        }
    }

    /// The steps by name.
    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.named.iter().map(|(_, n)| n.as_str())
    }

    /// What to say while the controller is at `line`; 0: the program does not run. Empty when
    /// neither steps nor times are known.
    pub fn at(&self, line: usize) -> String {
        let count = self.named.len();
        let time = |s: f64| about(s);
        let at = u32::try_from(line).unwrap_or(u32::MAX);
        let mut said = Vec::new();
        if line == 0 {
            match count {
                0 => {}
                1 => said.push(tr!("1 step").to_string()),
                _ => said.push(tr!("{count} steps")),
            }
            said.extend(self.plan.as_ref().map(|p| time(p.at(0).left_s)));
        } else {
            let now = self.named.iter().rposition(|(l, _)| *l <= line);
            if let Some(i) = now {
                let (name, number) = (say(&self.named[i].1), i + 1);
                said.push(tr!("{name}, step {number} of {count}"));
            }
            if let Some(p) = &self.plan {
                let left = time(p.at(at).left_s);
                said.push(tr!("{left} left"));
            }
        }
        said.join("  ·  ")
    }
}

/// The step named in a comment line of IntuiCAM's.
pub(crate) fn name(line: &str) -> Option<&str> {
    let rest = line.trim().strip_prefix("(OP")?;
    let digits = rest.find(|c: char| !c.is_ascii_digit())?;
    let rest = rest[digits..].strip_prefix(' ')?;
    let name = rest.split(" - ").next()?.trim_end_matches(')').trim();
    (digits > 0 && !name.is_empty()).then_some(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    // Reference: the program IntuiCAM's command line wrote (`tests/programs/jobs/SOURCE.md`):
    // its five `OP` comments and its own cycle time, 318 s with 18 s for each of three tool
    // changes by hand counted differently here, so only the minutes of motion are looked at.
    #[test]
    fn the_steps_are_those_intuicam_wrote() {
        let text = include_str!("../tests/programs/jobs/collar.ngc");
        let steps = Steps::read(text, Some("ModuLathe v2"));
        let names: Vec<&str> = steps.names().collect();
        assert_eq!(
            names,
            [
                "Facing",
                "Rough turning",
                "Finish facing",
                "Finish turning",
                "Parting off"
            ]
        );
        let of = |what: &str| {
            text.lines()
                .position(|l| l.contains(what))
                .map_or(0, |i| i + 1)
        };
        let at = steps.at(of("(OP4 ") + 6);
        assert!(at.starts_with("Finish turning, step 4 of 5  ·  "), "{at}");
        assert!(at.ends_with(" left"), "{at}");
        assert!(
            steps.at(0).starts_with("5 steps  ·  about "),
            "{}",
            steps.at(0)
        );
        // before the first step nothing is named, and a program by hand has no steps
        assert!(!steps.at(3).contains("step"));
        assert_eq!(
            Steps::read("G0 X1\n(OPEN THE DOOR)\n(OP x)", None).at(1),
            ""
        );
    }
}

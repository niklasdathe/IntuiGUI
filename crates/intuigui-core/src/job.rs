//! IntuiCAM's verdict on a program, and whether it may start (roadmap 3.3 and 5.5,
//! issue #53).
//!
//! IntuiCAM writes a job manifest, `<name>.intuijob`, beside the programs it posts
//! (IntuiCAM `docs/job-handoff.md`, crate `intuicam-job`). It names each program by file
//! name and SHA-256 and lists every finding of IntuiCAM's checks. This module finds the
//! manifest that names a program and asks IntuiCAM's own gate
//! ([`intuicam_job::Setup::gate`]) whether it may start, so the screen and IntuiCAM apply
//! one rule: a critical finding, or a file that is not the one checked, blocks the start.
//!
//! A program no manifest names is a plain program: it may start, and the screen says it
//! was not checked by IntuiCAM. A manifest that cannot be read blocks the programs it
//! mentions, since what it says about them is unknown.
//!
//! This is an operator aid, not a safety function: limits, E-stop and feed hold stay
//! with the controller and the hardware (roadmap, "Never in the safety chain").

use intuicam_job::{Block, Finding, Gate, Manifest, Severity};

pub use intuicam_job::EXTENSION;

/// What IntuiCAM's check says about one program.
#[derive(Debug, Clone, PartialEq)]
pub enum JobCheck {
    /// No job file names the program.
    NotChecked,
    /// A job file names it and nothing blocks it.
    Clear {
        /// The job file's name.
        job: String,
        /// Part name.
        part: String,
        /// Setup number (1, 2) and its work offset.
        setup: u8,
        /// Work offset the setup uses (`G54` …), if it names one.
        work_offset: Option<String>,
        /// The worst finding, if any.
        worst: Option<Severity>,
        /// The findings for this program and for the whole job.
        findings: Vec<Finding>,
    },
    /// It may not start.
    Blocked {
        /// The job file's name.
        job: String,
        /// Why, in words for the operator, most important first.
        reasons: Vec<String>,
        /// The findings for this program and for the whole job.
        findings: Vec<Finding>,
    },
}

impl JobCheck {
    /// `true` unless the check blocks the start.
    #[must_use]
    pub fn may_start(&self) -> bool {
        !matches!(self, JobCheck::Blocked { .. })
    }

    /// The first reason the start is blocked, for the run button.
    #[must_use]
    pub fn why_not(&self) -> Option<&str> {
        match self {
            JobCheck::Blocked { reasons, .. } => reasons.first().map(String::as_str),
            _ => None,
        }
    }
}

/// The check of the program `file` (its file name) whose bytes are `program`, given the
/// job files of its folder as `(file name, text)`.
#[must_use]
pub fn check_program(file: &str, program: &[u8], jobs: &[(String, String)]) -> JobCheck {
    for (name, text) in jobs {
        let manifest = match Manifest::from_json(text) {
            Ok(m) => m,
            Err(e) => {
                // A manifest that cannot be read may still name this program.
                if text.contains(&format!("\"{file}\"")) {
                    return JobCheck::Blocked {
                        job: name.clone(),
                        reasons: vec![format!("The job file {name} cannot be read: {e}.")],
                        findings: Vec::new(),
                    };
                }
                continue;
            }
        };
        let Some(setup) = manifest.setup_for(file) else {
            continue;
        };
        let findings: Vec<Finding> = manifest
            .findings
            .iter()
            .chain(&setup.findings)
            .cloned()
            .collect();
        return match setup.gate(program, &manifest.findings) {
            Gate::Clear(worst) => JobCheck::Clear {
                job: name.clone(),
                part: manifest.part.clone(),
                setup: setup.number,
                work_offset: setup.work_offset.clone(),
                worst,
                findings,
            },
            Gate::Blocked(blocks) => JobCheck::Blocked {
                job: name.clone(),
                reasons: blocks
                    .iter()
                    .map(|b| match b {
                        Block::Changed { .. } => format!(
                            "{file} was changed after IntuiCAM checked it. \
                             Post it again from IntuiCAM."
                        ),
                        Block::Critical(c) if c.len() == 1 => {
                            "IntuiCAM found a critical problem in this program.".to_string()
                        }
                        Block::Critical(c) => {
                            format!(
                                "IntuiCAM found {} critical problems in this program.",
                                c.len()
                            )
                        }
                    })
                    .collect(),
                findings,
            },
        };
    }
    JobCheck::NotChecked
}

#[cfg(test)]
mod tests {
    use super::*;
    use intuicam_job::{ProgramFile, Setup, Source};

    const PROGRAM: &[u8] = b"G7 G18 G21\nM30\n";

    fn job(severity: Severity) -> (String, String) {
        let mut m = Manifest::new("IntuiCAM test", "pin", "ModuLathe v2", "C45");
        m.setups.push(Setup {
            number: 1,
            work_offset: Some("G54".into()),
            program: ProgramFile::new("pin.ngc", PROGRAM, "linuxcnc"),
            blank: String::new(),
            tools: Vec::new(),
            cycle_time_s: 1.0,
            released_unverified: false,
            findings: vec![Finding {
                source: Source::Readback,
                severity,
                message: "x".into(),
            }],
        });
        ("pin.intuijob".into(), m.to_json())
    }

    // Reference: IntuiCAM's gate (`intuicam_job::Setup::gate`, itself checked against
    // IntuiCAM's release gate): only critical findings block.
    #[test]
    fn follows_intuicams_gate() {
        assert!(check_program("pin.ngc", PROGRAM, &[job(Severity::Incomplete)]).may_start());
        let c = check_program("pin.ngc", PROGRAM, &[job(Severity::Critical)]);
        assert!(!c.may_start());
        assert_eq!(
            c.why_not(),
            Some("IntuiCAM found a critical problem in this program.")
        );
    }

    // Reference: none outside; the rule of this module (a plain program may start, an
    // unreadable job file blocks the programs it names).
    #[test]
    fn plain_programs_and_unreadable_jobs() {
        assert_eq!(
            check_program("other.ngc", PROGRAM, &[job(Severity::Critical)]),
            JobCheck::NotChecked
        );
        let broken = (
            "pin.intuijob".to_string(),
            "{ \"file\": \"pin.ngc\"".to_string(),
        );
        assert!(!check_program("pin.ngc", PROGRAM, std::slice::from_ref(&broken)).may_start());
        assert!(check_program("other.ngc", PROGRAM, &[broken]).may_start());
    }
}

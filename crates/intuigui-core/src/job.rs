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

use intuicam_job::{Block, Clamping, Finding, Gate, Manifest, Outline, Severity, Tool};
use intuigui_protocol::ToolEntry;
use intuigui_words::tr;

use crate::readback::Checked;

pub use intuicam_job::EXTENSION;

/// What IntuiCAM's check says about one program.
#[derive(Debug, Clone, PartialEq)]
pub enum JobCheck {
    /// No job file names the program.
    NotChecked,
    /// No job file names the program, and it was read back here ([`crate::readback`]).
    ReadBack(Checked),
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
        /// What the setup starts from, in IntuiCAM's words.
        blank: String,
        /// The same as outlines `[z, r]` in the program's coordinates.
        work: Vec<Outline>,
        /// How it stands in the chuck.
        clamping: Box<Clamping>,
        /// The worst finding, if any.
        worst: Option<Severity>,
        /// The findings for this program and for the whole job.
        findings: Vec<Finding>,
        /// The tools the program calls, as IntuiCAM planned them.
        tools: Vec<Tool>,
        /// The program that has to run before this one: it turns the part that this one only
        /// parts off (`Manifest::runs_after`).
        after: Option<String>,
        /// The program that parts off the part this one leaves on its bar
        /// (`Manifest::parted_off_by`).
        parted_off_by: Option<String>,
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
        self.why_not().is_none()
    }

    /// A cleared program with what was found of its way on this machine (issue #150,
    /// [`crate::readback::check_travel`]): a move past a limit blocks it.
    #[must_use]
    pub fn and_travel(mut self, travel: &[Finding]) -> JobCheck {
        let JobCheck::Clear { job, findings, .. } = &mut self else {
            return self;
        };
        findings.extend_from_slice(travel);
        let past = travel.iter().find(|f| f.severity == Severity::Critical);
        if let Some(past) = past {
            return JobCheck::Blocked {
                job: job.clone(),
                reasons: vec![past.message.clone()],
                findings: findings.clone(),
            };
        }
        self
    }

    /// The tools the program calls, for a program IntuiCAM cleared.
    #[must_use]
    pub fn tools(&self) -> &[Tool] {
        match self {
            JobCheck::Clear { tools, .. } => tools,
            _ => &[],
        }
    }

    /// What the setup starts from, in IntuiCAM's words.
    #[must_use]
    pub fn blank(&self) -> Option<&str> {
        match self {
            JobCheck::Clear { blank, .. } => Some(blank),
            _ => None,
        }
    }

    /// How the work stands in the chuck.
    #[must_use]
    pub fn clamping(&self) -> Option<&Clamping> {
        match self {
            JobCheck::Clear { clamping, .. } => Some(clamping),
            _ => None,
        }
    }

    /// The work offset the setup names (`G54` …).
    #[must_use]
    pub fn work_offset(&self) -> Option<&str> {
        match self {
            JobCheck::Clear { work_offset, .. } => work_offset.as_deref(),
            _ => None,
        }
    }

    /// The program that has to run before this one.
    #[must_use]
    pub fn after(&self) -> Option<&str> {
        match self {
            JobCheck::Clear { after, .. } => after.as_deref(),
            _ => None,
        }
    }

    /// The program that parts off the part this one leaves on its bar.
    #[must_use]
    pub fn parted_off_by(&self) -> Option<&str> {
        match self {
            JobCheck::Clear { parted_off_by, .. } => parted_off_by.as_deref(),
            _ => None,
        }
    }

    /// The first reason the start is blocked, for the run button.
    #[must_use]
    pub fn why_not(&self) -> Option<&str> {
        match self {
            JobCheck::Blocked { reasons, .. } => Some(
                reasons
                    .first()
                    .map_or(tr!("Blocked by its job file."), String::as_str),
            ),
            JobCheck::ReadBack(c) => c.why_not(),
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
                let e = e.to_string();
                let e = crate::intuicam::say(&e);
                // A manifest that cannot be read may still name this program.
                if text.contains(&format!("\"{file}\"")) {
                    return JobCheck::Blocked {
                        job: name.clone(),
                        reasons: vec![tr!("The job file {name} cannot be read: {e}.")],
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
                blank: setup.blank.clone(),
                work: setup.work_mm.clone(),
                clamping: Box::new(setup.clamping),
                worst,
                findings,
                tools: setup.tools.clone(),
                after: manifest.runs_after(file).map(|s| s.program.file.clone()),
                parted_off_by: manifest.parted_off_by(file).map(|s| s.program.file.clone()),
            },
            Gate::Blocked(blocks) => JobCheck::Blocked {
                job: name.clone(),
                reasons: blocks
                    .iter()
                    .map(|b| match b {
                        Block::Changed { .. } => {
                            tr!("{file} was changed after IntuiCAM checked it. \
                             Post it again from IntuiCAM.")
                        }
                        Block::Critical(c) if c.len() == 1 => {
                            tr!("IntuiCAM found a critical problem in this program.").to_string()
                        }
                        Block::Critical(c) => {
                            tr!(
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

/// Nose radii closer than this are the same: LinuxCNC's tool table file keeps six
/// decimals of the diameter (LinuxCNC documentation, "Tool Table Format"; observed in the
/// sim's `tool.tbl`), and IntuiCAM writes the radius it planned with.
pub const RADIUS_TOLERANCE_MM: f64 = 0.001;

/// A tool of the job that the controller does not hold as IntuiCAM planned it (roadmap
/// 5.2, issue #59).
#[derive(Debug, Clone, PartialEq)]
pub enum ToolProblem {
    /// The controller's table has no tool of this number.
    Missing {
        /// Tool number.
        number: u32,
        /// The job's name for it.
        name: String,
    },
    /// The nose radius differs.
    Radius {
        /// Tool number.
        number: u32,
        /// The radius IntuiCAM planned with, mm.
        job_mm: f64,
        /// The radius in the controller's table, mm.
        table_mm: f64,
    },
    /// The tip orientation differs, or the table has none.
    Orientation {
        /// Tool number.
        number: u32,
        /// The orientation IntuiCAM planned with (LinuxCNC numbering 0–9).
        job: u8,
        /// The table's, if it has one.
        table: Option<u8>,
    },
    /// The controller's table could not be read.
    NoTable(String),
}

impl core::fmt::Display for ToolProblem {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            ToolProblem::Missing { number, name } => f.write_str(&tr!(
                "T{number} ({name}) is not in the machine's tool table."
            )),
            ToolProblem::Radius {
                number,
                job_mm,
                table_mm,
            } => f.write_str(&tr!(
                "T{number} has nose radius {table_mm} mm in the machine's tool table; \
                 IntuiCAM planned with {job_mm} mm."
            )),
            ToolProblem::Orientation { number, job, table } => match table {
                Some(t) => f.write_str(&tr!(
                    "T{number} has orientation {t} in the machine's tool table; \
                     IntuiCAM planned with {job}."
                )),
                None => f.write_str(&tr!(
                    "T{number} has no orientation in the machine's tool table; \
                     IntuiCAM planned with {job}."
                )),
            },
            ToolProblem::NoTable(e) => {
                f.write_str(&tr!("The machine's tool table cannot be read: {e}"))
            }
        }
    }
}

/// Compares the job's tools with the controller's table: each tool must be there with
/// the nose radius (within [`RADIUS_TOLERANCE_MM`]) and orientation IntuiCAM planned
/// with, because the controller's nose radius compensation and the tool's cutting edge
/// both follow the table. Any problem blocks the start, as IntuiCAM's own gate would.
#[must_use]
pub fn check_tools(job: &[Tool], table: &[ToolEntry]) -> Vec<ToolProblem> {
    let mut out = Vec::new();
    for t in job {
        let Some(e) = table.iter().find(|e| e.number == t.number) else {
            out.push(ToolProblem::Missing {
                number: t.number,
                name: t.name.clone(),
            });
            continue;
        };
        if (e.nose_radius - t.nose_radius_mm).abs() > RADIUS_TOLERANCE_MM {
            out.push(ToolProblem::Radius {
                number: t.number,
                job_mm: t.nose_radius_mm,
                table_mm: e.nose_radius,
            });
        }
        if e.orientation != Some(t.orientation) {
            out.push(ToolProblem::Orientation {
                number: t.number,
                job: t.orientation,
                table: e.orientation,
            });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use intuicam_job::{ProgramFile, Setup, Source, Step};

    const PROGRAM: &[u8] = b"G7 G18 G21\nM30\n";

    fn job(severity: Severity) -> (String, String) {
        let mut m = Manifest::new("IntuiCAM test", "pin", "ModuLathe v2", "C45");
        m.setups.push(Setup {
            number: 1,
            step: Step::Whole,
            work_offset: Some("G54".into()),
            program: ProgramFile::new("pin.ngc", PROGRAM, "linuxcnc"),
            blank: String::new(),
            clamping: Clamping {
                diameter_mm: 20.0,
                bore_mm: 0.0,
                length_mm: 50.0,
                stick_out_mm: 30.0,
                front_z_mm: 1.0,
                jaw_face_z_mm: -29.0,
                stop: None,
                tailstock: None,
            },
            work_mm: Vec::new(),
            tools: Vec::new(),
            cycle_time_s: 1.0,
            released_unverified: false,
            findings: vec![Finding {
                source: Source::Readback,
                severity,
                message: "x".into(),
                action: None,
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

    // Reference: IntuiCAM's `docs/job-handoff.md`, "Turn, scan, part off": the job file
    // names the program that turns and the one that parts off, in the order they run.
    #[test]
    fn a_program_that_parts_off_comes_after_the_one_that_turns() {
        let (name, text) = job(Severity::Info);
        let mut m = Manifest::from_json(&text).unwrap_or_else(|e| panic!("{e}"));
        m.setups[0].step = Step::Turning;
        let mut cut = m.setups[0].clone();
        cut.step = Step::PartingOff;
        cut.program = ProgramFile::new("pin_part_off.ngc", PROGRAM, "linuxcnc");
        m.setups.push(cut);
        let jobs = [(name, m.to_json())];
        let turns = check_program("pin.ngc", PROGRAM, &jobs);
        assert_eq!(turns.parted_off_by(), Some("pin_part_off.ngc"));
        assert_eq!(turns.after(), None);
        let cuts = check_program("pin_part_off.ngc", PROGRAM, &jobs);
        assert_eq!(cuts.after(), Some("pin.ngc"));
        assert_eq!(cuts.parted_off_by(), None);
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

    fn entry(number: u32, r: f64, q: Option<u8>) -> ToolEntry {
        ToolEntry {
            number,
            pocket: Some(number),
            x_offset: 0.0,
            z_offset: 0.0,
            x_wear: 0.0,
            z_wear: 0.0,
            nose_radius: r,
            orientation: q,
            comment: String::new(),
        }
    }

    // Reference: the job IntuiCAM's CLI wrote for the collar shaft
    // (`intuigui-app/tests/programs/jobs/collar.intuijob`: T1 r 0.4 Q2, T2 r 0.4 Q2,
    // T7 r 0.1 Q2) against the sim's ModuLathe v2 tool table (`configs/modulathe_v2/
    // tool.tbl` at 0309b48: T1 D0.8 Q2, T2 D0.4 Q2, no T7), read as LinuxCNC reads it.
    #[test]
    fn the_collar_job_against_the_sims_table() {
        let tool = |number, name: &str, r| Tool {
            number,
            name: name.into(),
            nose_radius_mm: r,
            orientation: 2,
            outline_mm: Vec::new(),
        };
        let job = [
            tool(1, "SCLCR1212-06", 0.4),
            tool(2, "SDJCR1212-07", 0.4),
            tool(7, "QA1212R-03", 0.1),
        ];
        let table = [
            entry(1, 0.4, Some(2)),
            entry(2, 0.2, Some(2)),
            entry(3, 0.1, Some(8)),
        ];
        assert_eq!(
            check_tools(&job, &table),
            [
                ToolProblem::Radius {
                    number: 2,
                    job_mm: 0.4,
                    table_mm: 0.2
                },
                ToolProblem::Missing {
                    number: 7,
                    name: "QA1212R-03".into()
                },
            ]
        );
        // within the file's rounding, and the same orientation: nothing to say
        let fine = [
            entry(1, 0.4004, Some(2)),
            entry(2, 0.4, Some(2)),
            entry(7, 0.1, Some(2)),
        ];
        assert!(check_tools(&job, &fine).is_empty());
        let turned = [
            entry(1, 0.4, Some(3)),
            entry(2, 0.4, None),
            entry(7, 0.1, Some(2)),
        ];
        assert_eq!(check_tools(&job, &turned).len(), 2);
    }
}

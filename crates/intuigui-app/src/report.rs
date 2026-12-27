//! What a scan says about the part: each size with its limits, the measured value and the
//! decision by ISO 14253-1, and for a part made from a drawing IntuiCAM's measurement report
//! as PDF (issue #75; roadmap backlog 8, step 8.5).
//!
//! Comparing, deciding and printing are IntuiCAM's (`intuicam_project::scan`,
//! `intuicam-report`): the report is the one its command line writes for the same scan
//! (`intuicam measurement-report`). This page never says more than was measured. A size
//! nobody measured is counted as such, and a simulated scan is marked everywhere.

use egui::{RichText, Ui};
use intuicam_analysis::TurnProfile;
use intuicam_geom::lathe::Zr;
use intuicam_project::Decision;
use intuicam_project::scan::{self, MeasuredProfile, ScanReport};
use intuicam_report::Header;
use intuigui_core::intuicam::{language, say};
use intuigui_words::tr;

use crate::design::{self, Role, space, text};
use crate::scan::{muted, said};
use crate::scan_cycle::{Made, Wanted};

/// One size.
#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    /// As on a drawing.
    pub label: String,
    /// The nominal size (mm).
    pub asked: f64,
    /// Where it is, front and back (mm, from the zero the part was scanned with), if it is a
    /// diameter on the outside.
    pub at: Option<[f64; 2]>,
    /// Smallest and largest permitted value.
    pub limits: [Option<f64>; 2],
    /// Mean of the measurement and its expanded uncertainty (k = 2).
    pub measured: Option<(f64, f64)>,
    /// By ISO 14253-1.
    pub decision: Decision,
}

/// The result of a scan.
#[derive(Debug, Clone)]
pub struct Report {
    /// The profile, with the zero of the drawing.
    pub profile: MeasuredProfile,
    /// The sizes that were measured or could have been.
    pub rows: Vec<Row>,
    /// Sizes of the drawing that a scan of the outside does not give.
    pub not_seen: usize,
    /// What the operator should know.
    pub notes: Vec<String>,
    /// Whether the scan is simulated.
    pub simulated: bool,
    /// The measurement report.
    pub pdf: Option<Vec<u8>>,
}

/// The IEC 60073 meaning of a decision.
pub fn role(d: Decision) -> Role {
    match d {
        Decision::Conform => Role::Normal,
        Decision::NonConform => Role::Emergency,
        Decision::Indeterminate => Role::Abnormal,
        Decision::Unmeasured => Role::Neutral,
    }
}

/// The decision in a word or two.
fn words(r: &Row) -> &'static str {
    let above = |(v, _): (f64, f64)| r.limits[1].is_some_and(|l| v > l);
    match r.decision {
        Decision::Conform => tr!("OK"),
        Decision::NonConform if r.measured.is_some_and(above) => tr!("Too large"),
        Decision::NonConform => tr!("Too small"),
        Decision::Indeterminate => tr!("Not sure"),
        Decision::Unmeasured => tr!("Not measured"),
    }
}

/// What a comparison leaves open.
fn notes_of(s: &ScanReport) -> Vec<String> {
    let open = s.excluded_text();
    let open = say(&open);
    if open.is_empty() {
        return Vec::new();
    }
    vec![tr!("The uncertainty leaves out: {open}.")]
}

impl Report {
    /// Of a part nobody knows: only the profile.
    pub fn of_unknown(profile: MeasuredProfile) -> Report {
        Report {
            simulated: profile.source.as_deref() == Some("sim"),
            profile,
            rows: Vec::new(),
            not_seen: 0,
            notes: Vec::new(),
            pdf: None,
        }
    }

    /// Of a scanned part after its change: the changed diameters against what was asked.
    /// A size typed without a fit has the general tolerance.
    pub fn of_changed(wanted: &Wanted, profile: MeasuredProfile) -> Report {
        let length = wanted.contour.last().map_or(0.0, |p| -p.z);
        let planned = TurnProfile {
            outer: wanted.contour.clone(),
            inner: Vec::new(),
            back_inner: Vec::new(),
            face_recesses: Vec::new(),
            length,
            max_radius: wanted.contour.iter().map(|p| p.r).fold(0.0, f64::max),
            through_bore: false,
            warnings: Vec::new(),
        };
        let s = scan::compare(
            &profile,
            &planned,
            &wanted.features,
            &wanted.fits,
            &wanted.thread_zones,
            wanted.quality,
        );
        let rows = s
            .diameters
            .iter()
            .map(|d| Row {
                label: match &d.zone.source {
                    intuicam_project::ToleranceSource::Iso286(class) => {
                        format!("Ø{} {class}", crate::scan::mm(d.zone.nominal_mm))
                    }
                    _ => format!(
                        "Ø{} ±{}",
                        crate::scan::mm(d.zone.nominal_mm),
                        crate::scan::mm(d.zone.upper_dev_mm)
                    ),
                },
                asked: d.zone.nominal_mm,
                at: Some([d.z_front, d.z_back]),
                limits: [Some(d.zone.lower_limit()), Some(d.zone.upper_limit())],
                measured: d.mean_mm.zip(d.uncertainty_mm),
                decision: d.decision,
            })
            .collect();
        Report {
            simulated: s.simulated(),
            rows,
            not_seen: 0,
            notes: notes_of(&s),
            pdf: None,
            profile,
        }
    }

    /// Of a part made from its drawing: IntuiCAM's measurement report.
    ///
    /// # Errors
    ///
    /// IntuiCAM's.
    pub fn of_made(
        made: &mut Made,
        mut profile: MeasuredProfile,
        header: &Header,
        name: &str,
    ) -> Result<Report, String> {
        let length = {
            let p = made.job.finished().map_err(|e| said(&e))?;
            p.profile.length
        };
        if made.turned {
            // back to the zero of the drawing
            for s in &mut profile.samples {
                s.z = s.z.map(|z| -length - z);
            }
        }
        let mut header = header.clone();
        let now = crate::scan::now();
        let digits: String = now.chars().filter(char::is_ascii_digit).collect();
        if header.issued.is_empty() {
            header.issued = now[..10].into();
        }
        if header.measured_on.is_empty() {
            header.measured_on = now[..10].into();
        }
        if header.number.is_empty() {
            header.number = format!("{digits}-{name}-{}", header.serial);
        }
        let r = intuicam_report::Report::new(&mut made.job, &profile, header, &[])
            .map_err(|e| said(&e))?;
        use intuicam_analysis::features::Side;
        use intuicam_report::Kind;
        let seen = |i: &&intuicam_report::Item| {
            i.value.is_some()
                || (matches!(i.kind, Kind::Diameter | Kind::Groove) && i.side == Side::Outer)
        };
        let rows: Vec<Row> = r
            .items
            .iter()
            .filter(seen)
            .map(|i| Row {
                label: say(&i.label).into_owned(),
                asked: i.nominal,
                at: i
                    .at
                    .filter(|_| matches!(i.kind, Kind::Diameter | Kind::Groove))
                    .map(|[front, back]| {
                        if made.turned {
                            [-length - back, -length - front]
                        } else {
                            [front, back]
                        }
                    }),
                limits: i.limits,
                measured: i.value.as_ref().map(|v| (v.mean, v.uncertainty)),
                decision: i.decision,
            })
            .collect();
        let mut notes = notes_of(&r.scan);
        let missing = r.missing();
        if !missing.is_empty() {
            notes.push(tr!(
                "The report has no {}. They can stand in report.toml beside the programs.",
                missing
                    .iter()
                    .map(|m| say(m))
                    .collect::<Vec<_>>()
                    .join(", ")
            ));
        }
        Ok(Report {
            simulated: r.scan.simulated(),
            not_seen: r.items.len() - rows.len(),
            rows,
            notes,
            pdf: Some(r.to_pdf_in(language())),
            profile,
        })
    }

    /// The measured outside, front to back.
    pub fn outline(&self) -> Vec<Zr> {
        let point = |s: &scan::Sample| Some(Zr::new(s.z?, s.r_mean?));
        let mut v: Vec<Zr> = self.profile.samples.iter().filter_map(point).collect();
        v.sort_by(|a, b| b.z.total_cmp(&a.z));
        v
    }

    /// The worst decision on what was measured.
    pub fn decision(&self) -> Decision {
        let has = |d| self.rows.iter().any(|r| r.decision == d);
        [
            Decision::NonConform,
            Decision::Indeterminate,
            Decision::Conform,
        ]
        .into_iter()
        .find(|d| has(*d))
        .unwrap_or(Decision::Unmeasured)
    }

    /// The result in a sentence.
    pub fn headline(&self) -> String {
        let n = |d| self.rows.iter().filter(|r| r.decision == d).count();
        let sizes = |n: usize| match n {
            1 => tr!("1 size is").to_string(),
            n => tr!("{n} sizes are"),
        };
        match self.decision() {
            Decision::NonConform => {
                tr!("{} outside the limits.", sizes(n(Decision::NonConform)))
            }
            Decision::Indeterminate => tr!(
                "{} too close to a limit to tell.",
                sizes(n(Decision::Indeterminate))
            ),
            Decision::Conform => tr!("Every size the scan measured is within its limits.").into(),
            Decision::Unmeasured => tr!("The scan measured none of the sizes.").into(),
        }
    }

    /// Draws the result in a sentence.
    pub fn headline_ui(&self, ui: &mut Ui) {
        design::marked(ui, role(self.decision()), space::S, |ui, ink| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new(self.headline()).font(text::body()).color(ink));
        });
    }

    /// Draws the sizes as a list.
    pub fn ui(&self, ui: &mut Ui) {
        let limit = |v: Option<f64>| v.map_or_else(|| "-".to_string(), |v| format!("{v:.3}"));
        egui::Grid::new("scan-rows")
            .num_columns(4)
            .spacing([space::M, space::S])
            .min_row_height(0.0)
            .show(ui, |ui| {
                for h in [tr!("Size"), tr!("Limits"), tr!("Measured"), ""] {
                    muted(ui, h);
                }
                ui.end_row();
                for r in &self.rows {
                    ui.label(&r.label);
                    let [lo, hi] = r.limits;
                    ui.label(match lo {
                        Some(_) => tr!("{} to {}", limit(lo), limit(hi)),
                        None => tr!("up to {}", limit(hi)),
                    });
                    ui.label(
                        r.measured
                            .map_or_else(|| "-".to_string(), |(v, u)| format!("{v:.4} ± {u:.4}")),
                    );
                    ui.label(words(r));
                    ui.end_row();
                }
            });
        if self.not_seen > 0 {
            muted(
                ui,
                &tr!(
                    "{} more sizes of the drawing were not measured: the scanner sees outside \
                     diameters only.",
                    self.not_seen
                ),
            );
        }
        for n in &self.notes {
            muted(ui, n);
        }
    }
}

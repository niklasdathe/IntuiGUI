//! IntuiCAM's fixed words in the language on the screen. IntuiCAM itself speaks English
//! (IntuiGUI issue #167); its sentences, such as the notes on a program, stay English.

use intuicam_analysis::features::FeatureKind;
use intuicam_cam::OperationKind;
use intuicam_job::Severity;
use intuicam_project::rework::End;
use intuicam_project::scan_part::ScannedFeature;
use intuicam_theme::Preference;
use intuigui_words::tr;

/// An operation of the plan.
pub fn operation(kind: OperationKind) -> &'static str {
    match kind {
        OperationKind::Facing => tr!("Facing"),
        OperationKind::FinishFacing => tr!("Finish facing"),
        OperationKind::Drilling => tr!("Drilling"),
        OperationKind::CentreDrilling => tr!("Centre drilling"),
        OperationKind::RoughTurning => tr!("Rough turning"),
        OperationKind::RoughBoring => tr!("Rough boring"),
        OperationKind::FinishTurning => tr!("Finish turning"),
        OperationKind::FinishBoring => tr!("Finish boring"),
        OperationKind::RestBoring => tr!("Rest boring"),
        OperationKind::BackTurning => tr!("Back turning"),
        OperationKind::Grooving => tr!("Grooving"),
        OperationKind::FaceGrooving => tr!("Face grooving"),
        OperationKind::Threading => tr!("Threading"),
        OperationKind::PartingOff => tr!("Parting off"),
    }
}

/// Which edge of a surface, before the word "edge".
pub fn end(end: End) -> &'static str {
    match end {
        End::Front => tr!("front"),
        End::Back => tr!("back"),
    }
}

/// A surface of a scanned part with its diameters.
pub fn surface(s: &ScannedFeature) -> String {
    let (f, b) = (s.d_front, s.d_back);
    match s.kind {
        FeatureKind::Diameter => format!("Ø{f:.3}"),
        FeatureKind::Groove => tr!("Groove {size}", size = format!("Ø{f:.3}")),
        FeatureKind::Chamfer => tr!("Chamfer Ø{f:.2} → Ø{b:.2}"),
        FeatureKind::Taper => tr!("Taper Ø{f:.3} → Ø{b:.3}"),
        FeatureKind::Round => tr!("Radius R{:.2}, Ø{f:.2} → Ø{b:.2}", s.radius),
        _ => tr!("Contour Ø{f:.2} → Ø{b:.2}"),
    }
}

/// How serious a note on a program is.
pub fn severity(s: Severity) -> &'static str {
    match s {
        Severity::Info => tr!("note"),
        Severity::Quality => tr!("quality"),
        Severity::Incomplete => tr!("incomplete"),
        Severity::Critical => tr!("critical"),
    }
}

/// Light, dark or like the system.
pub fn preference(p: Preference) -> &'static str {
    match p {
        Preference::Light => tr!("Light"),
        Preference::Dark => tr!("Dark"),
        Preference::System => tr!("Like the system"),
    }
}

//! Read-only ModuLathe v2 simulation. No commands, prediction or separate poll loop.
use egui::{Color32, Ui};
use intuicam_geom::{DMat4, DVec3};
use intuicam_nc::MachineKinematics;
use intuicam_tooling::{
    MachineAssembly, MachinePose, MachineProfile, StockForm, workpiece_stock_mesh,
};
use intuicam_view::view3d::{self, Orbit, PartMesh, Placed, Upright};
use intuigui_protocol::{Axis, MachineStatus};

const SIM: MachineKinematics = MachineKinematics::MODULATHE_V2_SIM;

fn sample(axes: &[(Axis, f64)], revs: Option<f64>) -> Option<MachinePose> {
    let get = |a| {
        axes.iter()
            .find(|(axis, _)| *axis == a)
            .map(|p| p.1)
            .filter(|v| v.is_finite())
    };
    Some(SIM.pose_at(
        get(Axis::X)?,
        get(Axis::Z)?,
        revs.filter(|v| v.is_finite()).unwrap_or_default().fract(),
    ))
}

enum Group {
    Fixed,
    Spindle,
    Carriage,
    Slide,
    Turret,
}

pub(super) struct Twin {
    diameter: u32,
    orbit: Orbit,
    assembly: MachineAssembly,
    parts: Vec<(Group, PartMesh)>,
}

impl Twin {
    pub(super) fn new() -> Self {
        Self::with_bar(30)
    }

    fn with_bar(diameter: u32) -> Self {
        let radius = f64::from(diameter) * 0.5;
        // Only the inexpensive parametric envelopes. No STEP reads in the status loop.
        let a = MachineAssembly::from_profile(&MachineProfile::modulathe_v2(), radius, None);
        let body = Color32::from_rgb(112, 132, 147);
        let steel = Color32::from_rgb(191, 205, 214);
        let stock = workpiece_stock_mesh(StockForm::RoundBar, radius, -8., -SIM.jaw_face_z_mm, 48);
        let mut parts = vec![
            (Group::Fixed, PartMesh::new(&a.headstock, body)),
            (Group::Spindle, PartMesh::new(&a.chuck_body, steel)),
            (
                Group::Spindle,
                PartMesh::new(&stock, Color32::from_rgb(215, 166, 91)),
            ),
            (Group::Carriage, PartMesh::new(&a.carriage, body)),
            (Group::Slide, PartMesh::new(&a.cross_slide, steel)),
            (
                Group::Turret,
                PartMesh::new(&a.turret_body, Color32::from_rgb(68, 173, 170)),
            ),
        ];
        parts.extend(
            a.chuck_jaws
                .iter()
                .map(|j| (Group::Spindle, PartMesh::new(j, body))),
        );
        Self {
            diameter,
            orbit: Orbit::MACHINE,
            assembly: a,
            parts,
        }
    }

    pub(super) fn show(&mut self, ui: &mut Ui, status: &MachineStatus) {
        ui.horizontal_wrapped(|ui| {
            ui.label("ModuLathe v2 simulation   ·   Uncut bar, 40 mm exposed");
            for diameter in [16, 20, 30] {
                if ui
                    .selectable_label(self.diameter == diameter, format!("Ø{diameter}"))
                    .clicked()
                    && diameter != self.diameter
                {
                    let orbit = self.orbit;
                    *self = Self::with_bar(diameter);
                    self.orbit = orbit;
                }
            }
            ui.label("No tool or collision check");
        });
        if status.velocity.is_some_and(|v| v.abs() > 0.0)
            || status
                .spindles
                .first()
                .and_then(|s| s.actual_rpm)
                .is_some_and(|v| v.abs() > 0.0)
        {
            ui.ctx().request_repaint();
        }
        let revs = status
            .spindles
            .first()
            .and_then(|s| s.revolutions)
            .filter(|r| r.is_finite());
        let Some(pose) = sample(&status.machine_position, revs) else {
            ui.label("Waiting for machine X and Z feedback");
            return;
        };
        let homed = [Axis::X, Axis::Z]
            .iter()
            .all(|a| status.homed.contains(&(*a, true)));
        let spindle = revs.map_or_else(
            || "No encoder · chuck angle unknown".into(),
            |r| format!("{:.1}°", r.rem_euclid(1.) * 360.),
        );
        ui.horizontal_wrapped(|ui| {
            ui.monospace(format!(
                "Machine   X radius {:.3}   Z {:.3} mm   ·   {spindle}",
                pose.x,
                pose.z + SIM.jaw_face_z_mm
            ));
            if !homed {
                ui.strong("Axes not homed");
            }
            if ui.button("Reset view").clicked() {
                self.orbit = Orbit::MACHINE;
            }
        });
        let tf = self.assembly.transforms(pose);
        let parts: Vec<_> = self
            .parts
            .iter()
            .map(|(group, part)| Placed {
                part,
                transform: match group {
                    Group::Fixed => DMat4::IDENTITY,
                    Group::Spindle => tf.spindle,
                    Group::Carriage => tf.carriage,
                    Group::Slide => tf.cross_slide,
                    Group::Turret => tf.turret,
                },
            })
            .collect();
        view3d::show_scene(
            ui,
            &mut self.orbit,
            Upright::MACHINE,
            DVec3::new(55., 0., 80.),
            250.,
            &parts,
            &[],
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    // Extracted from IntuiCAM tests/reference/linuxcnc/vismach/modulathe_v2_poses.json
    // (LinuxCNC f6d2c4e, Mesa). Each row has machine X, Z, turns and the min_min_min
    // positions of ShaftKey4x4, MiddlePlate and Toolpost60 in the machine frame.
    #[test]
    fn streamed_transforms_follow_vismach() {
        let rows: Vec<[f64; 12]> =
            serde_json::from_str(include_str!("../tests/reference/twin.json"))
                .unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(rows.len(), 45);
        let twin = Twin::new();
        let marker = |row: &[f64; 12], i: usize| DVec3::new(row[i], row[i + 1], row[i + 2]);
        let origin = DVec3::Z * SIM.jaw_face_z_mm;
        let home = &rows[0];
        let key = marker(home, 3) - origin;
        let carriage = marker(home, 6) - DVec3::Z * home[1];
        let slide = marker(home, 9) - DVec3::new(home[0], 0., home[1]);
        for row in &rows {
            let pose = sample(&[(Axis::X, row[0]), (Axis::Z, row[1])], Some(row[2]))
                .unwrap_or_else(|| panic!("missing pose"));
            let tf = twin.assembly.transforms(pose);
            let error = |pt: DVec3, i| (pt + origin).distance(marker(row, i));
            // Vismach sends an absolute angle to glRotatef in single precision.
            let angle = (std::f64::consts::TAU * row[2]).abs().max(1.);
            let ulp = 2f64.powi(angle.log2().floor() as i32 - 23);
            assert!(
                error(tf.spindle.transform_point3(key), 3) <= 0.01 + key.truncate().length() * ulp
            );
            assert!(error(tf.carriage.transform_point3(carriage), 6) <= 0.01);
            assert!(error(tf.cross_slide.transform_point3(slide), 9) <= 0.01);
        }
    }

    #[test]
    fn machine_axes_use_radius_and_sim_jaw_datum() {
        let axes = [(Axis::Z, -5.), (Axis::X, 12.)];
        let p = sample(&axes, Some(-2.25)).unwrap_or_else(|| panic!("missing pose"));
        assert_eq!((p.x, p.z), (12., 35.));
        let twin = Twin::new();
        let tf = twin.assembly.transforms(p);
        assert!(
            tf.spindle
                .transform_vector3(DVec3::X)
                .distance(DVec3::NEG_Y)
                < 1e-10
        );
        assert_eq!(
            tf.carriage.transform_point3(DVec3::ZERO),
            DVec3::new(0., 0., 35.)
        );
        assert_eq!(
            tf.cross_slide.transform_point3(DVec3::ZERO),
            DVec3::new(12., 0., 35.)
        );
    }
    #[test]
    fn drop_invalid_axes_and_never_infer_rotation_from_rpm() {
        assert!(sample(&[(Axis::X, 2.)], None).is_none());
        assert!(sample(&[(Axis::X, f64::NAN), (Axis::Z, 0.)], None).is_none());
        let axes = [(Axis::X, 0.), (Axis::Z, 0.)];
        assert_eq!(sample(&axes, None), sample(&axes, Some(0.)));
        assert_eq!(sample(&axes, Some(f64::NAN)), sample(&axes, None));
    }
}

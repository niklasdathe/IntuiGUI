//! Read-only 3D model of the machine that the controller names, moved by its status. No
//! commands, prediction or separate poll loop.
//!
//! The shapes are the machine's own, from its CAD (`lathe_model.rs`), where a folder with them
//! is known; until they are read, and for other machines, IntuiCAM's simplified ones (issues
//! #83, #139). A machine is known by the name in its configuration, which `linuxcnc-lathe-sim`
//! and IntuiCAM keep equal; one without a model is not shown as another machine.
use egui::{Color32, Ui};
use intuicam_geom::{DMat4, DVec3, TriMesh};
use intuicam_nc::MachineKinematics;
use intuicam_tooling::assembly::PoseTransforms;
use intuicam_tooling::{
    MachineAssembly, MachinePose, MachineProfile, StockForm, workpiece_stock_mesh,
};
use intuicam_view::view3d::{self, Orbit, PartMesh, Placed, Upright};
use intuigui_protocol::{Axis, MachineStatus, ToolEntry};
use intuigui_words::tr;

#[cfg(not(target_arch = "wasm32"))]
use crate::lathe_model::Loading;
#[cfg(not(target_arch = "wasm32"))]
use crate::twin_shapes::{Shapes, ToPhones};

fn sample(sim: MachineKinematics, axes: &[(Axis, f64)], revs: Option<f64>) -> Option<MachinePose> {
    let get = |a| {
        axes.iter()
            .find(|(axis, _)| *axis == a)
            .map(|p| p.1)
            .filter(|v| v.is_finite())
    };
    Some(sim.pose_at(
        get(Axis::X)?,
        get(Axis::Z)?,
        revs.filter(|v| v.is_finite()).unwrap_or_default().fract(),
    ))
}

/// Turns of the spindle since it was indexed, where the machine counts them.
fn revolutions(status: &MachineStatus) -> Option<f64> {
    let turns = status.spindles.first()?.revolutions?;
    turns.is_finite().then_some(turns)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Group {
    Fixed,
    Spindle,
    Carriage,
    Slide,
    Turret,
}

impl Group {
    /// All of them, in the order they are sent to phones.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) const ALL: [Group; 5] = [
        Group::Fixed,
        Group::Spindle,
        Group::Carriage,
        Group::Slide,
        Group::Turret,
    ];

    fn stands(self, tf: &PoseTransforms) -> DMat4 {
        match self {
            Group::Fixed => DMat4::IDENTITY,
            Group::Spindle => tf.spindle,
            Group::Carriage => tf.carriage,
            Group::Slide => tf.cross_slide,
            Group::Turret => tf.turret,
        }
    }
}

/// Where the view of the simplified machine looks, and the radius that fills it, mm.
pub(crate) const CENTRE: DVec3 = DVec3::new(55., 0., 80.);
pub(crate) const RADIUS: f64 = 250.;

const BAR: Color32 = Color32::from_rgb(215, 166, 91);

/// The simplified machine: only the inexpensive parametric envelopes.
fn solids(a: &MachineAssembly) -> Vec<(Group, &TriMesh, Color32)> {
    let body = Color32::from_rgb(112, 132, 147);
    let steel = Color32::from_rgb(191, 205, 214);
    let mut parts = vec![
        (Group::Fixed, &a.headstock, body),
        (Group::Spindle, &a.chuck_body, steel),
        (Group::Carriage, &a.carriage, body),
        (Group::Slide, &a.cross_slide, steel),
        (
            Group::Turret,
            &a.turret_body,
            Color32::from_rgb(68, 173, 170),
        ),
    ];
    parts.extend(a.chuck_jaws.iter().map(|j| (Group::Spindle, j, body)));
    parts
}

/// The machine the controller names, or why there is no picture of it.
pub(super) enum Twin {
    Model(Box<Model>),
    None(String),
}

impl Twin {
    pub(super) fn of(machine: Option<&str>) -> Self {
        let Some(name) = machine else {
            return Self::None(tr!("The controller does not say which machine it is.").into());
        };
        let known = [
            MachineProfile::intui_lathe(),
            MachineProfile::modulathe_v2(),
        ];
        match known.into_iter().find(|p| p.name == name) {
            Some(p) => Self::Model(Box::new(Model::with_bar(p, 30))),
            None => Self::None(tr!("There is no 3D model of this machine: {name}.")),
        }
    }

    /// Reads the machine's own model from `folder` in the background. The simplified one
    /// stands in until then.
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn set_model_folder(&mut self, folder: std::path::PathBuf) {
        if let Self::Model(m) = self {
            m.own = Loading::start(folder, m.profile.id.clone(), m.radius());
        }
    }

    /// Whether the machine's own model is still being read.
    pub(super) fn reading(&self) -> bool {
        #[cfg(not(target_arch = "wasm32"))]
        if let Self::Model(m) = self {
            return matches!(m.own, Loading::Reading(_));
        }
        false
    }

    /// The tool table, which says at which station of the turret each tool is.
    pub(super) fn set_tool_table(&mut self, table: &[ToolEntry]) {
        if let Self::Model(m) = self {
            m.stations = table
                .iter()
                .filter_map(|t| Some((t.number, t.pocket?)))
                .collect();
        }
    }

    /// The machine for phones: its shapes, and where they stand at `status`. `None` while
    /// the shapes are not ready yet, and for a machine without a picture.
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn for_phones(&mut self, status: &MachineStatus) -> Option<ToPhones> {
        match self {
            Self::Model(m) => m.for_phones(status),
            Self::None(_) => None,
        }
    }

    pub(super) fn show(&mut self, ui: &mut Ui, status: &MachineStatus) {
        match self {
            Self::Model(m) => m.show(ui, status),
            Self::None(why) => {
                ui.label(why.as_str());
            }
        }
    }
}

/// The uncut bar in the chuck, in the spindle's frame.
fn bar(sim: MachineKinematics, radius: f64) -> TriMesh {
    workpiece_stock_mesh(StockForm::RoundBar, radius, -8., -sim.jaw_face_z_mm, 48)
}

/// The model of one machine with a bar in its chuck.
pub(super) struct Model {
    profile: MachineProfile,
    sim: MachineKinematics,
    diameter: u32,
    orbit: Orbit,
    assembly: MachineAssembly,
    parts: Vec<(Group, PartMesh)>,
    /// The bar in the chuck, in the spindle's frame.
    bar: PartMesh,
    /// Tool number and station of the turret.
    stations: Vec<(u32, u32)>,
    /// The machine's own model.
    #[cfg(not(target_arch = "wasm32"))]
    own: Loading,
    /// What the phones get of it.
    #[cfg(not(target_arch = "wasm32"))]
    sent: Shapes,
}

impl Model {
    fn with_bar(profile: MachineProfile, diameter: u32) -> Self {
        let sim = MachineKinematics::for_machine(&profile.id);
        let radius = f64::from(diameter) * 0.5;
        let a = MachineAssembly::from_profile(&profile, radius, None);
        let parts = solids(&a)
            .into_iter()
            .map(|(group, mesh, color)| (group, PartMesh::new(mesh, color)))
            .collect();
        let bar = PartMesh::new(&bar(sim, radius), BAR);
        Self {
            profile,
            sim,
            diameter,
            orbit: Orbit::MACHINE,
            assembly: a,
            parts,
            bar,
            stations: Vec::new(),
            #[cfg(not(target_arch = "wasm32"))]
            own: Loading::None,
            #[cfg(not(target_arch = "wasm32"))]
            sent: Shapes::default(),
        }
    }

    /// Radius of the bar, mm.
    #[cfg(not(target_arch = "wasm32"))]
    fn radius(&self) -> f64 {
        f64::from(self.diameter) * 0.5
    }

    /// Another bar in the chuck.
    fn set_bar(&mut self, diameter: u32) {
        let new = Self::with_bar(self.profile.clone(), diameter);
        (self.diameter, self.assembly) = (new.diameter, new.assembly);
        (self.parts, self.bar) = (new.parts, new.bar);
        #[cfg(not(target_arch = "wasm32"))]
        if let Loading::Done(m) = &mut self.own {
            m.grip(f64::from(diameter) * 0.5);
        }
    }

    /// The turret station of the tool in use, where the tool table gives it.
    #[cfg(not(target_arch = "wasm32"))]
    fn station(&self, tool: Option<u32>) -> Option<u32> {
        let tool = tool?;
        let (_, station) = self.stations.iter().find(|(n, _)| *n == tool)?;
        (1..=8).contains(station).then_some(*station)
    }

    /// Where the machine's own model stands at `status`, and its turret station where the tool
    /// table gives it. `None` without the positions of X and Z.
    #[cfg(not(target_arch = "wasm32"))]
    fn own_pose(
        &self,
        own: &crate::lathe_model::LatheModel,
        status: &MachineStatus,
    ) -> Option<(MachinePose, Option<u32>)> {
        let mut pose = sample(self.sim, &status.machine_position, revolutions(status))?;
        let station = self.station(status.tool);
        pose.turret_angle_rad = own.station_angle(station.unwrap_or(1));
        Some((pose, station))
    }

    /// See [`Twin::for_phones`].
    #[cfg(not(target_arch = "wasm32"))]
    fn for_phones(&mut self, status: &MachineStatus) -> Option<ToPhones> {
        self.own.poll(self.radius());
        if matches!(self.own, Loading::Reading(_)) {
            return None;
        }
        let own = match &self.own {
            Loading::Done(own) => Some(own),
            _ => None,
        };
        let (sim, radius) = (self.sim, self.radius());
        let bar = || (bar(sim, radius), BAR);
        let (revision, file) = self
            .sent
            .file((self.diameter, own.is_some()), || match own {
                Some(own) => crate::twin_shapes::own(own, bar()),
                None => crate::twin_shapes::simplified(&solids(&self.assembly), bar()),
            })?;
        let (moves, station) = if let Some(own) = own {
            let (pose, station) = self.own_pose(own, status)?;
            (own.moves(&pose), station)
        } else {
            let revs = revolutions(status);
            let mut pose = sample(self.sim, &status.machine_position, revs)?;
            pose.turret_angle_rad = 0.0;
            let tf = self.assembly.transforms(pose);
            (Group::ALL.iter().map(|g| g.stands(&tf)).collect(), None)
        };
        let (up, centre, radius) = crate::twin_shapes::view(own.is_some());
        let now = intuigui_bridge::feed::Machine3d {
            revision,
            moves: moves
                .iter()
                .map(intuigui_viewer::machine3d::to_feed)
                .collect(),
            up: up.to_array(),
            centre: centre.to_array(),
            radius,
            bar_diameter: self.diameter,
            simplified: own.is_none(),
            station,
            fine: file.fine.is_some(),
        };
        Some((now, file))
    }

    /// How the turret is drawn, for the operator. `None` where it is not drawn as it stands.
    fn turret_says(&self, status: &MachineStatus) -> Option<String> {
        #[cfg(not(target_arch = "wasm32"))]
        if matches!(self.own, Loading::Done(_)) {
            return Some(self.station(status.tool).map_or_else(
                || tr!("Station not known, drawn at 1").into(),
                |s| tr!("Turret at station {s}"),
            ));
        }
        #[cfg(target_arch = "wasm32")]
        let _ = status;
        None
    }

    /// What the picture is drawn from, for the operator.
    fn source(&self) -> String {
        let name = &self.profile.name;
        #[cfg(not(target_arch = "wasm32"))]
        match &self.own {
            Loading::None => {}
            Loading::Reading(_) => return tr!("{name}, simplified · reading its 3D model …"),
            Loading::Done(_) => return tr!("{name}, lid left out"),
            Loading::Failed(why) => {
                return tr!("{name}, simplified · its 3D model cannot be read: {why}");
            }
        }
        tr!("{name}, simplified")
    }

    fn show(&mut self, ui: &mut Ui, status: &MachineStatus) {
        #[cfg(not(target_arch = "wasm32"))]
        self.own.poll(self.radius());
        ui.horizontal_wrapped(|ui| {
            ui.label(tr!(
                "{}   ·   Uncut bar, {:.0} mm out",
                self.source(),
                -self.sim.jaw_face_z_mm
            ));
            for diameter in [16, 20, 30] {
                if ui
                    .selectable_label(self.diameter == diameter, format!("Ø{diameter}"))
                    .clicked()
                    && diameter != self.diameter
                {
                    self.set_bar(diameter);
                }
            }
            ui.label(tr!("No tool or collision check"));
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
        let revs = revolutions(status);
        let Some(pose) = sample(self.sim, &status.machine_position, revs) else {
            ui.label(tr!("Waiting for machine X and Z feedback"));
            return;
        };
        let homed = [Axis::X, Axis::Z]
            .iter()
            .all(|a| status.homed.contains(&(*a, true)));
        let spindle = revs.map_or_else(
            || tr!("No encoder · chuck angle unknown").into(),
            |r| format!("{:.1}°", r.rem_euclid(1.) * 360.),
        );
        ui.horizontal_wrapped(|ui| {
            ui.monospace(tr!(
                "Machine   X radius {:.3}   Z {:.3} mm   ·   {spindle}",
                pose.x,
                pose.z + self.sim.jaw_face_z_mm
            ));
            if !homed {
                ui.strong(tr!("Axes not homed"));
            }
            if let Some(says) = self.turret_says(status) {
                ui.label(says);
            }
            if ui.button(tr!("Reset view")).clicked() {
                self.orbit = Orbit::MACHINE;
            }
        });
        self.draw(ui, status);
    }

    /// The machine as it stands at `status`, in the room left in `ui`.
    fn draw(&mut self, ui: &mut Ui, status: &MachineStatus) {
        let revs = revolutions(status);
        let Some(mut pose) = sample(self.sim, &status.machine_position, revs) else {
            return;
        };
        #[cfg(not(target_arch = "wasm32"))]
        if let Loading::Done(own) = &self.own
            && let Some((pose, _)) = self.own_pose(own, status)
        {
            let mut parts = own.placed(&pose);
            parts.push(Placed {
                part: &self.bar,
                transform: DMat4::from_rotation_z(pose.spindle_angle_rad),
            });
            view3d::show_scene(
                ui,
                &mut self.orbit,
                Upright::SLANT_BED,
                crate::lathe_model::CENTRE,
                crate::lathe_model::RADIUS,
                &parts,
                &[],
            );
            return;
        }
        pose.turret_angle_rad = 0.0;
        let tf = self.assembly.transforms(pose);
        let bar = std::iter::once((&Group::Spindle, &self.bar));
        let parts: Vec<_> = self
            .parts
            .iter()
            .map(|(group, part)| (group, part))
            .chain(bar)
            .map(|(group, part)| Placed {
                part,
                transform: group.stands(&tf),
            })
            .collect();
        view3d::show_scene(
            ui,
            &mut self.orbit,
            Upright::MACHINE,
            CENTRE,
            RADIUS,
            &parts,
            &[],
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const SIM: MachineKinematics = MachineKinematics::MODULATHE_V2_SIM;

    fn model(name: &str) -> Model {
        match Twin::of(Some(name)) {
            Twin::Model(m) => *m,
            Twin::None(why) => panic!("{why}"),
        }
    }

    // Reference: `[EMC]MACHINE` of `linuxcnc-lathe-sim`'s `configs/intui_lathe/machine.inc`
    // and `configs/modulathe_v2/machine.inc` (2e92aeb), and where their headers put the jaw
    // face: Z -100 on the Intui lathe, Z -40 on the ModuLathe.
    #[test]
    fn the_model_follows_the_machine_the_controller_names() {
        let intui = model("Intui lathe (1.5 kW servo spindle)");
        assert_eq!(
            (intui.profile.id.as_str(), intui.sim.jaw_face_z_mm),
            ("intui-lathe", -100.0)
        );
        let modu = model("ModuLathe v2");
        assert_eq!(
            (modu.profile.id.as_str(), modu.sim.jaw_face_z_mm),
            ("modulathe-v2", -40.0)
        );
        for unknown in [None, Some("Bench CNC lathe (LinuxCNC)"), Some("")] {
            assert!(matches!(Twin::of(unknown), Twin::None(_)), "{unknown:?}");
        }
    }

    // Extracted from IntuiCAM tests/reference/linuxcnc/vismach/modulathe_v2_poses.json
    // (LinuxCNC f6d2c4e, Mesa). Each row has machine X, Z, turns and the min_min_min
    // positions of ShaftKey4x4, MiddlePlate and Toolpost60 in the machine frame.
    #[test]
    fn streamed_transforms_follow_vismach() {
        let rows: Vec<[f64; 12]> =
            serde_json::from_str(include_str!("../tests/reference/twin.json"))
                .unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(rows.len(), 45);
        let twin = model("ModuLathe v2");
        let marker = |row: &[f64; 12], i: usize| DVec3::new(row[i], row[i + 1], row[i + 2]);
        let origin = DVec3::Z * SIM.jaw_face_z_mm;
        let home = &rows[0];
        let key = marker(home, 3) - origin;
        let carriage = marker(home, 6) - DVec3::Z * home[1];
        let slide = marker(home, 9) - DVec3::new(home[0], 0., home[1]);
        for row in &rows {
            let pose = sample(SIM, &[(Axis::X, row[0]), (Axis::Z, row[1])], Some(row[2]))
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
        let p = sample(SIM, &axes, Some(-2.25)).unwrap_or_else(|| panic!("missing pose"));
        assert_eq!((p.x, p.z), (12., 35.));
        let twin = model("ModuLathe v2");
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
        assert!(sample(SIM, &[(Axis::X, 2.)], None).is_none());
        assert!(sample(SIM, &[(Axis::X, f64::NAN), (Axis::Z, 0.)], None).is_none());
        let axes = [(Axis::X, 0.), (Axis::Z, 0.)];
        assert_eq!(sample(SIM, &axes, None), sample(SIM, &axes, Some(0.)));
        assert_eq!(sample(SIM, &axes, Some(f64::NAN)), sample(SIM, &axes, None));
    }

    // Reference: LinuxCNC's own `vismach.py` drawing the Intui lathe of `linuxcnc-lathe-sim`
    // (`tests/reference/twin_intui.json`, extracted from IntuiCAM's recording
    // `tests/reference/linuxcnc/vismach/intui_lathe_poses.json`): the poses with the turret
    // locked at a station. The status here is what a controller sends: X, Z, the turns of the
    // spindle and a tool number, whose station the tool table gives. Needs the lathe's model
    // (`INTUIGUI_MODELS_DIR`, a `linuxcnc-lathe-sim` checkout); skips otherwise.
    #[test]
    fn the_lathes_own_model_follows_the_status_as_in_vismach() {
        use intuicam_io::machine_model::exported::ExportedGroup;
        use intuigui_controller::Controller;
        #[derive(serde::Deserialize)]
        struct Marker {
            group: ExportedGroup,
            point: [f64; 3],
        }
        #[derive(serde::Deserialize)]
        struct Pose {
            x: f64,
            z: f64,
            revolutions: f64,
            station: u32,
            at: Vec<[f64; 3]>,
        }
        #[derive(serde::Deserialize)]
        struct Recording {
            markers: Vec<Marker>,
            poses: Vec<Pose>,
        }
        let Some(folder) = std::env::var_os("INTUIGUI_MODELS_DIR") else {
            eprintln!("skipped: set INTUIGUI_MODELS_DIR");
            return;
        };
        let rec: Recording =
            serde_json::from_str(include_str!("../tests/reference/twin_intui.json"))
                .unwrap_or_else(|e| panic!("{e}"));
        let config = intuigui_backend_mock::MockConfig::intui_lathe();
        let mut lathe = model(&config.name);
        lathe.own = Loading::start(folder.into(), "intui-lathe".into(), 15.0);
        while matches!(lathe.own, Loading::Reading(_)) {
            std::thread::sleep(std::time::Duration::from_millis(20));
            lathe.own.poll(15.0);
        }
        let Loading::Done(own) = &lathe.own else {
            panic!("no model: {}", lathe.source());
        };
        // tool numbers that are not the station's
        let tool = |station: u32| 10 + station;
        lathe.stations = (1..=8).map(|s| (tool(s), s)).collect();
        let mut status = intuigui_backend_mock::MockLathe::new(config)
            .status()
            .unwrap_or_else(|e| panic!("{e}"));
        assert!(rec.poses.len() >= 8 && rec.markers.len() >= 7);
        for p in &rec.poses {
            status.machine_position = vec![(Axis::X, p.x), (Axis::Z, p.z)];
            status.spindles[0].revolutions = Some(p.revolutions);
            status.tool = Some(tool(p.station));
            let (pose, station) = lathe
                .own_pose(own, &status)
                .unwrap_or_else(|| panic!("missing pose"));
            assert_eq!(station, Some(p.station));
            for (m, at) in rec.markers.iter().zip(&p.at) {
                let to = own
                    .motion(m.group, &pose)
                    .transform_point3(DVec3::from(m.point));
                let to = DVec3::from(lathe.sim.to_machine(to.to_array()));
                let off = to.distance(DVec3::from(*at));
                assert!(off < 0.01, "{:?} is {off} mm off Vismach", m.group);
            }
        }
    }

    /// What `draw` shows on a graphics card, 600 × 500.
    fn picture(mut draw: impl FnMut(&mut Ui)) -> image::RgbaImage {
        use eframe::egui_wgpu;
        use egui_kittest::wgpu::{WgpuTestRenderer, create_render_state, default_wgpu_setup};
        let mut options = egui_wgpu::WgpuConfiguration {
            wgpu_setup: default_wgpu_setup(),
            ..Default::default()
        };
        intuicam_view::gpu::ask_for(&mut options);
        let card = create_render_state(options.wgpu_setup, egui_wgpu::RendererOptions::PREDICTABLE);
        let mut h = egui_kittest::Harness::builder()
            .with_size(egui::vec2(600.0, 500.0))
            .with_theme(egui::Theme::Light)
            .with_context_setup({
                let card = card.clone();
                move |ctx: &egui::Context| {
                    crate::design::install(ctx);
                    intuicam_view::gpu::install(ctx, &card);
                }
            })
            .renderer(WgpuTestRenderer::from_render_state(card))
            .build_ui(|ui| draw(ui));
        for _ in 0..4 {
            h.step();
        }
        h.render().unwrap_or_else(|e| panic!("render: {e}"))
    }

    // Reference: the exact solids of the Intui lathe (STEP), drawn by the lathe's own screen,
    // which makes them as fine as the view needs (differential, issue #185): close up, the
    // finer file is nearer to that picture than the first one.
    #[test]
    fn a_phone_that_looks_closely_gets_a_rounder_machine() {
        use intuigui_controller::Controller;
        use std::time::{Duration, Instant};
        let Some(folder) = std::env::var_os("INTUIGUI_MODELS_DIR") else {
            eprintln!("skipped: set INTUIGUI_MODELS_DIR");
            return;
        };
        let config = intuigui_backend_mock::MockConfig::intui_lathe();
        let mut lathe = model(&config.name);
        lathe.own = Loading::start(folder.into(), "intui-lathe".into(), 15.0);
        lathe.orbit = Orbit {
            zoom: 8.0,
            ..Orbit::MACHINE
        };
        let mut status = intuigui_backend_mock::MockLathe::new(config)
            .status()
            .unwrap_or_else(|e| panic!("{e}"));
        status.machine_position = vec![(Axis::X, 40.0), (Axis::Z, -60.0)];
        let begin = Instant::now();
        let (now, files) = loop {
            if let Some((now, files)) = lathe.for_phones(&status)
                && now.fine
            {
                break (now, files);
            }
            assert!(begin.elapsed().as_secs() < 600, "{}", lathe.source());
            std::thread::sleep(Duration::from_millis(50));
        };
        let fine = files.fine.unwrap_or_else(|| panic!("no finer file"));
        println!(
            "{} kB, finer {} kB",
            files.first.len() / 1000,
            fine.len() / 1000
        );
        let phone = |file: &[u8]| {
            let shapes = intuigui_viewer::machine3d::Shapes::read(file);
            let mut shapes = shapes.unwrap_or_else(|e| panic!("{e}"));
            shapes.look_from(lathe.orbit);
            picture(|ui| shapes.ui(ui, &now))
        };
        let (first, fine) = (phone(&files.first), phone(&fine));
        // the screen makes its parts finer beside the drawing: until nothing changes for 5 s
        let mut screen = picture(|ui| lathe.draw(ui, &status));
        let mut since = Instant::now();
        while since.elapsed() < Duration::from_secs(5) {
            std::thread::sleep(Duration::from_millis(500));
            let next = picture(|ui| lathe.draw(ui, &status));
            if next != screen {
                (screen, since) = (next, Instant::now());
            }
            assert!(begin.elapsed().as_secs() < 900, "the screen never settles");
        }
        if let Some(dir) = std::env::var_os("INTUIGUI_TWIN_DIR") {
            for (who, img) in [("first", &first), ("fine", &fine), ("screen", &screen)] {
                let to = std::path::Path::new(&dir).join(format!("close-{who}.png"));
                img.save(to).unwrap_or_else(|e| panic!("{e}"));
            }
        }
        let off = |img: &image::RgbaImage| {
            let apart = |(a, b): &(&image::Rgba<u8>, &image::Rgba<u8>)| {
                a.0.iter().zip(b.0).any(|(a, b)| a.abs_diff(b) > 16)
            };
            img.pixels().zip(screen.pixels()).filter(apart).count()
        };
        let (first, fine) = (off(&first), off(&fine));
        println!("pixels unlike the screen's: {first}, finer {fine}");
        assert!(2 * fine < first, "{fine} of {first}");
    }

    // Reference: the 3D view on the lathe's screen, fed with the same status (differential,
    // issue #146): what a phone draws from the file and the feed is that picture. For both
    // machines in their simplified shapes, and for the Intui lathe's own where its model is
    // there (`INTUIGUI_MODELS_DIR`).
    #[test]
    fn a_phone_draws_the_same_machine() {
        use intuigui_controller::Controller;
        let folder = std::env::var_os("INTUIGUI_MODELS_DIR");
        let mut cases = vec![("ModuLathe v2", None), ("intui", None)];
        match folder {
            Some(f) => cases.push(("intui", Some(f))),
            None => eprintln!("own model skipped: set INTUIGUI_MODELS_DIR"),
        }
        let config = intuigui_backend_mock::MockConfig::intui_lathe();
        for (name, folder) in cases {
            let own = folder.is_some();
            let mut lathe = model(if name == "intui" { &config.name } else { name });
            if let Some(f) = folder {
                lathe.own = Loading::start(f.into(), "intui-lathe".into(), 15.0);
            }
            lathe.stations = vec![(7, 3)];
            let mut status = intuigui_backend_mock::MockLathe::new(config.clone())
                .status()
                .unwrap_or_else(|e| panic!("{e}"));
            status.machine_position = vec![(Axis::X, 40.0), (Axis::Z, -60.0)];
            status.spindles[0].revolutions = Some(4.15);
            status.tool = Some(7);
            let begin = std::time::Instant::now();
            let (now, file) = loop {
                if let Some(ready) = lathe.for_phones(&status) {
                    break ready;
                }
                assert!(begin.elapsed().as_secs() < 400, "{}", lathe.source());
                std::thread::sleep(std::time::Duration::from_millis(20));
            };
            assert_eq!((now.simplified, now.station), (!own, own.then_some(3)));
            println!("{name}: {} kB, own shapes: {own}", file.first.len() / 1000);
            // through the feed's own text, as a phone gets it
            let text = serde_json::to_string(&now).unwrap_or_else(|e| panic!("{e}"));
            let now = serde_json::from_str(&text).unwrap_or_else(|e| panic!("{e}"));
            let mut shapes = intuigui_viewer::machine3d::Shapes::read(&file.first)
                .unwrap_or_else(|e| panic!("{e}"));
            let phone = picture(|ui| shapes.ui(ui, &now));
            let screen = picture(|ui| lathe.draw(ui, &status));
            if let Some(dir) = std::env::var_os("INTUIGUI_TWIN_DIR") {
                for (who, img) in [("phone", &phone), ("screen", &screen)] {
                    let to = std::path::Path::new(&dir).join(format!("{name}-{own}-{who}.png"));
                    img.save(to).unwrap_or_else(|e| panic!("{e}"));
                }
            }
            let background = screen.get_pixel(1, 1);
            let drawn = screen.pixels().filter(|p| *p != background).count();
            assert!(drawn > 20_000, "{name}: {drawn} pixels");
            let apart = |a: &image::Rgba<u8>, b: &image::Rgba<u8>| {
                a.0.iter().zip(b.0).any(|(a, b)| a.abs_diff(b) > 16)
            };
            let other = (phone.pixels().zip(screen.pixels())).filter(|(a, b)| apart(a, b));
            let other = other.count();
            // single precision on the way moves a silhouette over a pixel here and there
            assert!(
                other * 1000 < drawn,
                "{name}: {other} of {drawn} pixels differ"
            );
        }
    }
}

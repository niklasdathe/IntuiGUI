//! The machine from its own CAD, as the 3D page draws it: the Intui lathe's bed, headstock,
//! chuck, slides, turret and tailstock instead of boxes and discs (issue #139).
//!
//! IntuiCAM's reader (`intuicam_io::machine_model::exported`) gives the parts and says what
//! moves with what, so both apps show the same machine. Not in the browser demo, which has
//! no files.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, TryRecvError, channel};

use egui::Color32;
use intuicam_geom::{DMat4, DVec3, SurfaceMesh};
use intuicam_io::machine_model::exported::{ExportedGroup, ExportedMachine, ExportedPart};
use intuicam_tooling::MachinePose;
use intuicam_view::view3d::{PartMesh, Placed};
use intuigui_viewer::glb;
use intuigui_viewer::glb::Group;

/// Where the view looks, in the machine's frame (`z = 0` on the jaws, `+X` to the turret).
pub(crate) const CENTRE: DVec3 = DVec3::new(45.0, 0.0, 80.0);
/// Radius that fills the view, mm.
pub(crate) const RADIUS: f64 = 215.0;

/// The folder with the machines' models that a LinuxCNC configuration belongs to: the first
/// one above `ini` with a `machines.json`, as `linuxcnc-lathe-sim` is laid out.
pub fn folder_of(ini: &Path) -> Option<PathBuf> {
    let ini = std::fs::canonicalize(ini).ok()?;
    ini.ancestors()
        .skip(1)
        .find(|d| d.join("machines.json").is_file())
        .map(Path::to_path_buf)
}

/// The lid, the screen and the stop button on it stand between the eye and the work.
fn hides_the_work(p: &ExportedPart) -> bool {
    p.group == ExportedGroup::Lid
        || (p.group == ExportedGroup::Static
            && (p.name.starts_with("display") || p.name == "stop_button"))
}

/// How far the drawn surface may lie from the exact one before the view comes close, mm.
pub(crate) const CHORD: f64 = 0.1;

/// The same for phones that look closely (issue #185). Of the Intui lathe that is half as many
/// triangles again, 22 MB instead of 15; 0.01 mm would be 42 MB.
pub(crate) const FINE_CHORD: f64 = 0.03;

/// A part drawn from its exact solids: `surface` gives them to a chord, and the view asks
/// again for a finer one when it comes close.
fn drawn(
    [r, g, b]: [u8; 3],
    surface: impl Fn(f64) -> Result<SurfaceMesh, String> + Send + Sync + 'static,
) -> Result<PartMesh, String> {
    let mesh = PartMesh::from_surface(&surface(CHORD)?, Color32::from_rgb(r, g, b));
    Ok(mesh.refined_by(CHORD, move |chord| surface(chord).ok()))
}

fn part(p: &ExportedPart) -> Result<PartMesh, String> {
    let solid = p.clone();
    drawn(p.color, move |chord| solid.surface(chord)).map_err(|e| format!("{}: {e}", p.name))
}

/// Makes the shapes of a machine for phones to a chord in mm ([`LatheModel::shapes`]).
pub(crate) type MakeShapes = Box<dyn Fn(f64) -> Result<Vec<Group>, String> + Send>;

/// The machine's parts, ready to draw.
pub(crate) struct LatheModel {
    machine: ExportedMachine,
    /// Mesh and index into `machine.parts`.
    parts: Vec<(PartMesh, usize)>,
    /// As `machine.bellows`.
    bellows: Vec<PartMesh>,
}

impl LatheModel {
    fn new(mut machine: ExportedMachine, bar_radius: f64) -> Result<Self, String> {
        machine.grip(bar_radius);
        let parts = machine
            .parts
            .iter()
            .enumerate()
            .filter(|(_, p)| !hides_the_work(p))
            .map(|(i, p)| Ok((part(p)?, i)))
            .collect::<Result<_, String>>()?;
        let bellows = machine
            .bellows
            .iter()
            .map(|b| {
                let solid = b.clone();
                drawn(b.color, move |chord| solid.surface(chord))
            })
            .collect::<Result<_, String>>()?;
        Ok(Self {
            machine,
            parts,
            bellows,
        })
    }

    /// Closes the jaws on a bar of `radius`, mm.
    pub(crate) fn grip(&mut self, radius: f64) {
        self.machine.grip(radius);
        for (mesh, i) in &mut self.parts {
            let p = &self.machine.parts[*i];
            // the same solids were drawn before, only further in or out
            if p.group == ExportedGroup::Spindle
                && let Ok(moved) = part(p)
            {
                *mesh = moved;
            }
        }
    }

    /// Turn of the turret's disc with `station` (from 1) at the work, radians.
    pub(crate) fn station_angle(&self, station: u32) -> f64 {
        self.machine.station_angle(station)
    }

    /// How `group` has moved at `pose`, the turret locked.
    pub(crate) fn motion(&self, group: ExportedGroup, pose: &MachinePose) -> DMat4 {
        self.machine.motion(group, pose, 0.0)
    }

    /// The groups that move together, in the order of [`Self::shapes`].
    fn groups(&self) -> Vec<ExportedGroup> {
        let mut groups = Vec::new();
        for (_, i) in &self.parts {
            let g = self.machine.parts[*i].group;
            if !groups.contains(&g) {
                groups.push(g);
            }
        }
        groups
    }

    /// Makes what [`Self::placed`] draws, as it is before a view comes close: a group for all
    /// that moves together, then one for each bellows. For a thread of its own.
    pub(crate) fn shapes(&self) -> MakeShapes {
        let shape = |name: &str, [r, g, b]: [u8; 3], mesh| glb::Part {
            name: name.into(),
            color: Color32::from_rgb(r, g, b),
            mesh,
        };
        let groups: Vec<(ExportedGroup, Vec<ExportedPart>)> = self
            .groups()
            .into_iter()
            .map(|g| {
                let parts = self.parts.iter().map(|(_, i)| &self.machine.parts[*i]);
                (g, parts.filter(|p| p.group == g).cloned().collect())
            })
            .collect();
        let bellows = self.machine.bellows.clone();
        Box::new(move |chord| {
            let mut out = Vec::new();
            for (group, parts) in &groups {
                let parts = parts
                    .iter()
                    .map(|p| Ok(shape(&p.name, p.color, p.surface(chord)?)))
                    .collect::<Result<_, String>>()?;
                let name = group.name().into();
                out.push(Group { name, parts });
            }
            for b in &bellows {
                let parts = vec![shape("bellows", b.color, b.surface(chord)?)];
                let name = "bellows".into();
                out.push(Group { name, parts });
            }
            Ok(out)
        })
    }

    /// Where each group of [`Self::shapes`] stands at `pose`.
    pub(crate) fn moves(&self, pose: &MachinePose) -> Vec<DMat4> {
        let groups = self.groups().into_iter().map(|g| self.motion(g, pose));
        let bellows = self.machine.bellows.iter();
        groups
            .chain(bellows.map(|b| self.machine.stretched(b, pose)))
            .collect()
    }

    /// Every part where it stands at `pose`.
    pub(crate) fn placed(&self, pose: &MachinePose) -> Vec<Placed<'_>> {
        let parts = self.parts.iter().map(|(part, i)| Placed {
            part,
            transform: self.motion(self.machine.parts[*i].group, pose),
        });
        let bellows = self
            .bellows
            .iter()
            .zip(&self.machine.bellows)
            .map(|(part, b)| Placed {
                part,
                transform: self.machine.stretched(b, pose),
            });
        parts.chain(bellows).collect()
    }
}

/// How far the machine's own model is.
pub(crate) enum Loading {
    /// No folder was named, or it has no model of this machine.
    None,
    /// Being read in the background.
    Reading(Receiver<Result<Option<LatheModel>, String>>),
    /// Read.
    Done(Box<LatheModel>),
    /// It cannot be read, and why.
    Failed(String),
}

impl Loading {
    /// Starts reading the machine `id` from `folder`, holding a bar of `bar_radius` mm.
    pub(crate) fn start(folder: PathBuf, id: String, bar_radius: f64) -> Self {
        let (out, result) = channel();
        let read = move || {
            // the page may be gone by then
            let _ = out.send(
                ExportedMachine::from_sim(&folder, &id)
                    .and_then(|m| m.map(|m| LatheModel::new(m, bar_radius)).transpose()),
            );
        };
        match std::thread::Builder::new()
            .name("machine model".into())
            .spawn(read)
        {
            Ok(_) => Self::Reading(result),
            Err(e) => Self::Failed(e.to_string()),
        }
    }

    /// Takes the model over once it is read, holding a bar of `bar_radius` mm.
    pub(crate) fn poll(&mut self, bar_radius: f64) {
        let Self::Reading(result) = self else {
            return;
        };
        *self = match result.try_recv() {
            Err(TryRecvError::Empty) => return,
            // a panic in the reader drops the sender
            Err(TryRecvError::Disconnected) => Self::Failed("the reader stopped".into()),
            Ok(Err(why)) => Self::Failed(why),
            Ok(Ok(None)) => Self::None,
            Ok(Ok(Some(mut m))) => {
                m.grip(bar_radius);
                Self::Done(Box::new(m))
            }
        };
    }
}

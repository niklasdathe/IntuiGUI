//! The shapes of the 3D twin on their way to phones (issue #146): the file they fetch once,
//! made in the background when somebody can watch.

use std::sync::mpsc::{Receiver, TryRecvError, channel};

use egui::Color32;
use intuicam_geom::{DVec3, SurfaceMesh, TriMesh};
use intuicam_view::view3d::Upright;
use intuigui_bridge::feed::Machine3d;
use intuigui_bridge::server::Shapes as Files;
use intuigui_viewer::glb::{self, Group, Part};

use crate::lathe_model::{self, CHORD, FINE_CHORD, LatheModel, MakeShapes};
use crate::twin;

/// The machine as it stands, and the files with its shapes.
pub type ToPhones = (Machine3d, Files);

/// What the shapes were made for: diameter of the bar, and whether they are the machine's own.
type Of = (u32, bool);

#[derive(Default)]
enum File {
    /// Not asked for, or it could not be made.
    #[default]
    None,
    Making(Receiver<Vec<u8>>),
    /// The finer ones may still be made.
    Made(Files, Receiver<Vec<u8>>),
}

/// The file with the shapes, made again when they change.
#[derive(Default)]
pub(crate) struct Shapes {
    of: Option<Of>,
    revision: u64,
    file: File,
}

impl Shapes {
    /// The file for `of` and its revision, once it is made; `make` gives what makes it.
    pub(crate) fn file(
        &mut self,
        of: Of,
        make: impl FnOnce() -> MakeShapes,
    ) -> Option<(u64, Files)> {
        if self.of != Some(of) {
            self.of = Some(of);
            self.revision += 1;
            let (out, result) = channel();
            let make = make();
            let (up, ..) = view(of.1);
            let work = move || {
                // only the machine's own shapes are known exactly
                let chords = [CHORD, FINE_CHORD];
                for chord in &chords[..if of.1 { 2 } else { 1 }] {
                    let Ok(groups) = make(*chord) else { return };
                    // the page may be gone by then
                    if out.send(glb::write(&groups, up)).is_err() {
                        return;
                    }
                }
            };
            let thread = std::thread::Builder::new().name("shapes for phones".into());
            self.file = match thread.spawn(work) {
                Ok(_) => File::Making(result),
                Err(_) => File::None,
            };
        }
        self.file = match std::mem::take(&mut self.file) {
            File::Making(result) => match result.try_recv() {
                Err(TryRecvError::Empty) => File::Making(result),
                Ok(file) => {
                    let first = file.into();
                    File::Made(Files { first, fine: None }, result)
                }
                Err(TryRecvError::Disconnected) => File::None,
            },
            File::Made(mut files, result) => {
                if let Ok(file) = result.try_recv() {
                    files.fine = Some(file.into());
                }
                File::Made(files, result)
            }
            File::None => File::None,
        };
        match &self.file {
            File::Made(file, _) => Some((self.revision, file.clone())),
            _ => None,
        }
    }
}

/// How the lathe's screen looks at the machine: up, centre and radius.
pub(crate) fn view(own: bool) -> (DVec3, DVec3, f64) {
    if own {
        let up = Upright::SLANT_BED.up.normalize();
        (up, lathe_model::CENTRE, lathe_model::RADIUS)
    } else {
        (Upright::MACHINE.up, twin::CENTRE, twin::RADIUS)
    }
}

fn plain(name: &str, mesh: &TriMesh, color: Color32) -> Part {
    let mesh = SurfaceMesh {
        positions: mesh.positions.clone(),
        triangles: mesh.triangles.clone(),
        ..SurfaceMesh::default()
    };
    Part {
        name: name.into(),
        color,
        mesh,
    }
}

/// The machine's own shapes with the bar in its spindle.
pub(crate) fn own(own: &LatheModel, bar: (TriMesh, Color32)) -> MakeShapes {
    let make = own.shapes();
    Box::new(move |chord| {
        let mut groups = make(chord)?;
        let spindle = groups.iter_mut().find(|g| g.name == "spindle");
        let spindle = spindle.ok_or("the model has no spindle")?;
        spindle.parts.push(plain("bar", &bar.0, bar.1));
        Ok(groups)
    })
}

/// The simplified shapes, in the order of [`twin::Group::ALL`].
pub(crate) fn simplified(
    solids: &[(twin::Group, &TriMesh, Color32)],
    bar: (TriMesh, Color32),
) -> MakeShapes {
    let bar = (twin::Group::Spindle, &bar.0, bar.1);
    let groups = twin::Group::ALL.map(|g| Group {
        name: format!("{g:?}").to_lowercase(),
        parts: solids
            .iter()
            .chain([&bar])
            .filter(|(of, ..)| *of == g)
            .map(|(_, mesh, color)| plain("solid", mesh, *color))
            .collect(),
    });
    Box::new(move |_| Ok(groups.clone().into()))
}

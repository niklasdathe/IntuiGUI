//! The shapes of the 3D twin on their way to phones (issue #146): the file they fetch once,
//! made in the background when somebody can watch.

use std::sync::Arc;
use std::sync::mpsc::{Receiver, TryRecvError, channel};

use egui::Color32;
use intuicam_geom::{DVec3, SurfaceMesh, TriMesh};
use intuicam_view::view3d::Upright;
use intuigui_bridge::feed::Machine3d;
use intuigui_viewer::glb::{self, Group, Part};

use crate::lathe_model::{self, LatheModel, MakeShapes};
use crate::twin;

/// The machine as it stands, and the file with its shapes.
pub type ToPhones = (Machine3d, Arc<[u8]>);

/// What the shapes were made for: diameter of the bar, and whether they are the machine's own.
type Of = (u32, bool);

#[derive(Default)]
enum File {
    /// Not asked for, or it could not be made.
    #[default]
    None,
    Making(Receiver<Option<Vec<u8>>>),
    Made(Arc<[u8]>),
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
    ) -> Option<(u64, Arc<[u8]>)> {
        if self.of != Some(of) {
            self.of = Some(of);
            self.revision += 1;
            let (out, result) = channel();
            let make = make();
            let (up, ..) = view(of.1);
            let work = move || {
                // the page may be gone by then
                let _ = out.send(make().ok().map(|groups| glb::write(&groups, up)));
            };
            let thread = std::thread::Builder::new().name("shapes for phones".into());
            self.file = match thread.spawn(work) {
                Ok(_) => File::Making(result),
                Err(_) => File::None,
            };
        }
        if let File::Making(result) = &self.file {
            match result.try_recv() {
                Err(TryRecvError::Empty) => {}
                Ok(Some(file)) => self.file = File::Made(file.into()),
                Ok(None) | Err(TryRecvError::Disconnected) => self.file = File::None,
            }
        }
        match &self.file {
            File::Made(file) => Some((self.revision, file.clone())),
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
    Box::new(move || {
        let mut groups = make()?;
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
    Box::new(move || Ok(groups.into()))
}

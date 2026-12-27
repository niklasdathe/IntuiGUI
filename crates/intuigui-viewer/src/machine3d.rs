//! The machine in 3D as the lathe's screen draws it (issue #146): that screen sends its shapes
//! once ([`crate::glb`]) and with every snapshot where each group of them stands. Both draw
//! with `intuicam-view`, so the phone knows nothing of any machine and cannot differ.

use egui::{RichText, Ui};
use intuicam_geom::{DMat4, DVec3};
use intuicam_view::view3d::{self, Orbit, PartMesh, Placed, Upright};
use intuigui_bridge::feed::Machine3d;
use intuigui_words::tr;

use crate::design::{self, text};
use crate::glb;

/// Zoom from which the first shapes, 0.1 mm off the exact ones at most, look angular: on a
/// phone 1200 pixels wide a machine of 430 mm has 2.8 pixels to the millimetre at zoom 1, so
/// they are more than half a pixel off from zoom 2.
const CLOSE: f64 = 2.0;

/// The shapes of a machine, ready to draw, and how it is looked at.
pub struct Shapes {
    groups: Vec<Vec<PartMesh>>,
    orbit: Orbit,
}

/// A group's placement as the feed carries it: turn and stretch by columns, then the shift.
pub fn to_feed(m: &DMat4) -> [f64; 12] {
    let c = [m.x_axis, m.y_axis, m.z_axis, m.w_axis];
    std::array::from_fn(|i| c[i / 3][i % 3])
}

/// The placement back from the feed.
pub fn from_feed(m: &[f64; 12]) -> DMat4 {
    let c = |i: usize| DVec3::new(m[3 * i], m[3 * i + 1], m[3 * i + 2]);
    DMat4::from_cols(
        c(0).extend(0.0),
        c(1).extend(0.0),
        c(2).extend(0.0),
        c(3).extend(1.0),
    )
}

impl Shapes {
    /// Reads the file the lathe's screen sent.
    pub fn read(file: &[u8]) -> Result<Shapes, String> {
        let part = |p: glb::Part| {
            let m = &p.mesh;
            if m.normals.is_empty() {
                let at = |t: &[u32; 3]| t.map(|i| m.positions[i as usize]);
                PartMesh::from_tris(m.triangles.iter().map(at).collect(), p.color)
            } else {
                PartMesh::from_surface(m, p.color)
            }
        };
        let groups = glb::read(file)?
            .into_iter()
            .map(|g| g.parts.into_iter().map(part).collect())
            .collect();
        Ok(Shapes {
            groups,
            orbit: Orbit::MACHINE,
        })
    }

    /// Whether the view is so close that finer shapes are worth fetching.
    pub fn is_close(&self) -> bool {
        self.orbit.zoom >= CLOSE
    }

    /// Looks at the machine from `orbit`.
    pub fn look_from(&mut self, orbit: Orbit) {
        self.orbit = orbit;
    }

    /// Looks at the machine as `other` did.
    pub fn look_like(&mut self, other: &Shapes) {
        self.orbit = other.orbit;
    }

    /// Draws the machine as it stands, in the room left in `ui`. A finger turns it, two
    /// zoom, a double tap puts it back.
    pub fn ui(&mut self, ui: &mut Ui, now: &Machine3d) {
        let room = ui.available_rect_before_wrap();
        let touched = ui
            .input(|i| i.multi_touch())
            .filter(|t| room.contains(t.start_pos));
        if let Some(t) = touched {
            self.orbit.zoom = (self.orbit.zoom * f64::from(t.zoom_delta)).clamp(0.2, 20.0);
        }
        let parts: Vec<Placed<'_>> = self
            .groups
            .iter()
            .zip(&now.moves)
            .flat_map(|(parts, m)| {
                let transform = from_feed(m);
                parts.iter().map(move |part| Placed { part, transform })
            })
            .collect();
        let upright = Upright {
            right: DVec3::Z,
            up: DVec3::from(now.up),
        };
        view3d::show_scene(
            ui,
            &mut self.orbit,
            upright,
            DVec3::from(now.centre),
            now.radius,
            &parts,
            &[],
        );
    }
}

/// What the picture is and what it leaves out.
pub fn caption(ui: &mut Ui, now: &Machine3d) {
    let mut words = vec![tr!("Uncut bar Ø{}", now.bar_diameter)];
    if now.simplified {
        words.insert(0, tr!("Simplified shapes").into());
    } else {
        words.push(now.station.map_or_else(
            || tr!("Station not known, drawn at 1").into(),
            |s| tr!("Turret at station {s}"),
        ));
    }
    let ink = design::palette(ui.ctx()).ink_muted;
    ui.label(
        RichText::new(words.join("   ·   "))
            .font(text::small())
            .color(ink),
    );
}

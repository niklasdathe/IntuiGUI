//! Which way the turret stands while a long part is scanned (issue #147).
//!
//! A part that stands out more than about 150 mm is scanned with the scanner pushed forward on
//! its foot, nearer to the turret. Tools that stand far out of the disc are in its way there,
//! except in the places where they pass beside it. So the turret is turned first, and only a
//! tool for which there is no such place has to come out.
//!
//! The rule and its numbers are IntuiLATHE's (`mechanics/design/scan_head.py`: `turn_for_scan`,
//! `LONG_SPOTS`, `LONG_TIP`; `mechanics/design/concept.py`: `BEAM_D`, `SCAN_SHIFT`), checked
//! there for collisions on the model of the whole lathe. Calculated: nothing has been built.

use intuicam_tooling::{MachineProfile, Tool, ToolKind, ToolLibrary};
use intuigui_protocol::ToolEntry;
use intuigui_words::tr;

/// How much nearer to the tools the beam is with the scanner in front (mm): `SCAN_SHIFT`.
pub const SHIFT: f64 = 49.5;

/// Up to here a tool may stand in front of the tool plane anywhere (mm): `LONG_TIP`.
pub const LONG_TIP: f64 = 33.0;

/// Stations after the one at the work where a long tool passes beside the scanner, the best
/// first: `LONG_SPOTS`.
const SPOTS: [u32; 3] = [2, 1, 5];

/// The longest tool in front of the disc and the thickest that pass there (mm).
const LONGEST: f64 = 90.0;
const THICKEST: f64 = 16.0;

/// How far a tool stands in front of the tool plane and how thick it is, as IntuiCAM's
/// library has it (mm).
fn in_library(t: &Tool, face_z: f64) -> (f64, f64) {
    match &t.kind {
        ToolKind::Drill { diameter: d, .. }
        | ToolKind::CentreDrill {
            shank_diameter: d, ..
        } => {
            let end = |z: f64, q: &intuicam_geom::lathe::Zr| z.max(q.z);
            let parts = t.holder_parts();
            (parts.iter().flatten().fold(0.0, end) - face_z, *d)
        }
        ToolKind::Turning {
            body: Some(b),
            internal: true,
            ..
        }
        | ToolKind::Threading {
            body: Some(b),
            internal: true,
            ..
        } => (b.plan.last().map_or(b.l1, |p| p[0]) - face_z, b.h),
        // the tip of an outside tool is the tool plane
        _ => (0.0, 0.0),
    }
}

/// A station whose tool is in the scanner's way unless the turret stands right.
#[derive(Debug, Clone, PartialEq)]
pub struct Long {
    /// The station.
    pub station: u32,
    /// The tools of the table that belong there. One of them is in it.
    pub tools: Vec<String>,
    /// Whether it passes beside the scanner in the right place.
    passes: bool,
}

/// What to do with the turret before the scanner is pushed forward.
#[derive(Debug, Clone, PartialEq)]
pub struct Turn {
    /// The tool that is turned to the work, and its station.
    pub tool: u32,
    /// Its station.
    pub station: u32,
    /// What passes beside the scanner then.
    pub stay: Vec<Long>,
    /// What has to come out.
    pub take_out: Vec<Long>,
    /// Tools whose length nobody knows.
    pub look: Vec<String>,
}

/// The station to turn to and the long stations that have to be emptied: as few as possible,
/// then the best places, then the lowest station. `at_work` are the stations that can be
/// called.
fn best(long: &[Long], at_work: &[u32], stations: u32) -> Option<(u32, Vec<u32>)> {
    let rate = |w: u32| {
        let place = |l: &Long| {
            let after = (l.station + stations - w) % stations;
            let spot = SPOTS.iter().position(|s| *s == after);
            spot.filter(|_| l.passes)
        };
        let out: Vec<u32> = long
            .iter()
            .filter(|l| place(l).is_none())
            .map(|l| l.station)
            .collect();
        let sum: usize = long.iter().filter_map(place).sum();
        (out.len(), sum, w, out)
    };
    let mut all: Vec<_> = at_work.iter().map(|w| rate(*w)).collect();
    all.sort();
    all.into_iter().next().map(|(.., w, out)| (w, out))
}

/// How the turret has to stand, from the machine's tool table. `loaded` is the tool at the
/// work now.
///
/// # Errors
///
/// When it cannot be told.
pub fn turn(
    lathe: &MachineProfile,
    table: &[ToolEntry],
    loaded: Option<u32>,
) -> Result<Turn, String> {
    let geometry = lathe
        .turret_geometry
        .as_ref()
        .ok_or(tr!("The shape of this lathe's turret is not known."))?;
    let stations = lathe.tool_changer.stations();
    let libraries = ToolLibrary::builtin();
    let library = |e: &ToolEntry| {
        let same = |t: &&Tool| {
            t.number == e.number && intuigui_core::holder::same_name(&e.comment, &t.name)
        };
        libraries.iter().find_map(|l| {
            l.tools
                .iter()
                .find(same)
                .map(|t| (in_library(t, geometry.face_z), l.station_of(t.number)))
        })
    };
    // the tip of T1, an outside tool, is the tool plane
    let zero = table.iter().find(|e| e.number == 1).map(|e| e.z_offset);
    let measured = |e: &ToolEntry| {
        let any = table.iter().any(|e| e.z_offset != 0.0);
        zero.filter(|_| any && (e.z_offset != 0.0 || e.number == 1))
            .map(|z| e.z_offset - z)
    };
    let mut in_place: Vec<(u32, u32)> = Vec::new();
    let mut long: Vec<Long> = Vec::new();
    let mut look = Vec::new();
    for e in table {
        let known = library(e);
        let stop = (lathe.bar_stop.as_ref()).filter(|b| {
            b.tool == e.number && intuigui_core::holder::same_name(&e.comment, &b.name)
        });
        let place = e.pocket.filter(|p| *p > 0);
        let usual = known.and_then(|k| k.1).or(stop.map(|b| b.station));
        let Some(station) = place.or(usual) else {
            continue;
        };
        if !(1..=stations).contains(&station) {
            continue;
        }
        in_place.push((station, e.number));
        let name = format!("T{} {}", e.number, e.comment.trim());
        // the longer of the two, if the table and the library both say something
        let ahead = [measured(e), known.map(|k| k.0.0), stop.map(|b| b.reach)]
            .into_iter()
            .flatten()
            .reduce(f64::max);
        let Some(ahead) = ahead else {
            look.push(tr!("{} in station {station}", name.trim_end()));
            continue;
        };
        if ahead <= LONG_TIP {
            continue;
        }
        let thick = known.map_or(0.0, |k| k.0.1);
        // the rule is for round tools in the disc's bores; the bar stop stands further out
        let passes = stop.is_none() && ahead + geometry.face_z <= LONGEST && thick <= THICKEST;
        let name = name.trim_end().to_string();
        match long.iter_mut().find(|l| l.station == station) {
            Some(l) => {
                l.tools.push(name);
                l.passes &= passes;
            }
            None => long.push(Long {
                station,
                tools: vec![name],
                passes,
            }),
        }
    }
    let mut at_work: Vec<u32> = in_place.iter().map(|p| p.0).collect();
    at_work.sort_unstable();
    at_work.dedup();
    let now = loaded.and_then(|t| in_place.iter().find(|p| p.1 == t));
    // without a long tool it may stay as it stands
    let (station, out) = match now {
        Some((s, _)) if long.is_empty() => (*s, Vec::new()),
        _ => best(&long, &at_work, stations)
            .ok_or(tr!("The machine's tool table has no tool in the turret."))?,
    };
    let tool = now
        .filter(|p| p.0 == station)
        .or(in_place.iter().find(|p| p.0 == station))
        .map(|p| p.1)
        .ok_or(tr!("The machine's tool table has no tool in the turret."))?;
    let (take_out, stay) = long.into_iter().partition(|l| out.contains(&l.station));
    Ok(Turn {
        tool,
        station,
        stay,
        take_out,
        look,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn long(stations: &[u32]) -> Vec<Long> {
        let one = |s: &u32| Long {
            station: *s,
            tools: Vec::new(),
            passes: true,
        };
        stations.iter().map(one).collect()
    }

    // Reference: IntuiLATHE's own `turn_for_scan`, called for every set of long stations
    // (`tests/reference/turret/SOURCE.md`).
    #[test]
    fn the_turret_turns_as_intuilathe_says() {
        let all: Vec<u32> = (1..=8).collect();
        let numbers = |t: &str| -> Vec<u32> {
            t.split_whitespace()
                .filter_map(|n| n.parse().ok())
                .collect()
        };
        let table = include_str!("../tests/reference/turret/turn_for_scan.txt");
        for line in table.lines() {
            let parts: Vec<Vec<u32>> = line.split('|').map(numbers).collect();
            let want = (parts[1][0], parts[2].clone());
            assert_eq!(best(&long(&parts[0]), &all, 8), Some(want), "{line}");
        }
        assert_eq!(table.lines().count(), 255);
    }

    // No outside reference: a regression test. The turret is turned by calling a tool, so a
    // station without one cannot be turned to; the next best place is taken.
    #[test]
    fn a_station_without_a_tool_is_not_turned_to() {
        let at = best(&long(&[6]), &[1, 2, 3, 5, 6, 7, 8], 8);
        assert_eq!(at, Some((5, vec![])));
    }
}

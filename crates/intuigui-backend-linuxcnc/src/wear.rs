//! How much of each tool's offset is wear (issue #137).
//!
//! LinuxCNC's tool table has one offset per tool and axis and none for wear (LinuxCNC
//! documentation, "Tool Table Format"), and `G43` applies that one. Its second offset,
//! `G43.2`, would need a word in every program. So the table holds the tool's own offset and
//! its wear together, which every program and every other screen uses, and the share that is
//! wear stands in a file of IntuiGUI's own beside the table (`tool.tbl.wear`).
//!
//! Each line also names the offset the share belongs to. If the table holds another one,
//! the tool has been set anew by something else (a touch-off on another screen, `G10` in a
//! program, a power cut halfway): the whole offset is then the tool's own and the wear is 0.
//! What the machine uses is always the table.

use std::collections::BTreeMap;
use std::fmt::Write;
use std::path::{Path, PathBuf};

use intuigui_protocol::{Axis, ToolEntry, ToolValues};

/// Offsets this near are the same: the table holds six decimals.
const SAME: f64 = 2e-6;

const HEAD: &str = "; Wear of the tools, written by IntuiGUI: the part of each offset in the tool \
                    table that is wear, and the offset it belongs to\n";

/// A tool's wear, mm; `X` radial.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Wear {
    x: f64,
    z: f64,
    of_x: f64,
    of_z: f64,
}

impl Wear {
    /// The wear in values that are about to be written.
    pub fn of(t: &ToolValues) -> Wear {
        Wear {
            x: t.x_wear,
            z: t.z_wear,
            of_x: t.x_offset,
            of_z: t.z_offset,
        }
    }

    /// The same with no wear along `axis`.
    pub fn without(self, axis: Axis) -> Wear {
        match axis {
            Axis::X => Wear { x: 0.0, ..self },
            Axis::Z => Wear { z: 0.0, ..self },
            _ => self,
        }
    }

    /// Writes the wear into a tool read from the table, where it belongs to its offsets.
    pub fn put(self, tool: &mut ToolEntry) {
        if (self.of_x - tool.x_offset).abs() < SAME {
            tool.x_wear = self.x;
        }
        if (self.of_z - tool.z_offset).abs() < SAME {
            tool.z_wear = self.z;
        }
    }
}

/// The wear file of a tool table.
pub fn path(table: &Path) -> PathBuf {
    let mut p = table.as_os_str().to_owned();
    p.push(".wear");
    p.into()
}

/// The wear file's lines; one that cannot be read is left out.
pub fn parse(text: &str) -> BTreeMap<u32, Wear> {
    text.lines()
        .filter_map(|line| {
            let mut words = line.split(';').next()?.split_whitespace();
            let tool = words.next()?.strip_prefix('T')?.parse().ok()?;
            let mut value = |letter: char| -> Option<f64> {
                let v: f64 = words.next()?.strip_prefix(letter)?.parse().ok()?;
                v.is_finite().then_some(v)
            };
            let (x, z) = (value('X')?, value('Z')?);
            (words.next()? == "of").then_some(())?;
            let mut value = |letter: char| words.next()?.strip_prefix(letter)?.parse().ok();
            let (of_x, of_z) = (value('X')?, value('Z')?);
            Some((tool, Wear { x, z, of_x, of_z }))
        })
        .collect()
}

/// The text of the wear file. Tools without wear are left out.
pub fn text(wear: &BTreeMap<u32, Wear>) -> String {
    let mut out = HEAD.to_string();
    for (tool, w) in wear.iter().filter(|(_, w)| w.x != 0.0 || w.z != 0.0) {
        let _ = writeln!(
            out,
            "T{tool} X{:.7} Z{:.7} of X{:.7} Z{:.7}",
            w.x, w.z, w.of_x, w.of_z
        );
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tool(x_offset: f64, z_offset: f64) -> ToolEntry {
        ToolEntry {
            number: 1,
            pocket: None,
            x_offset,
            z_offset,
            x_wear: 0.0,
            z_wear: 0.0,
            nose_radius: 0.4,
            orientation: Some(2),
            comment: String::new(),
        }
    }

    // No outside reference for the file, which is IntuiGUI's own: regression test. That the
    // table then holds the sum is checked against LinuxCNC in `tests/tool_table.rs`.
    #[test]
    fn wear_holds_only_for_the_offset_it_belongs_to() {
        let w = Wear {
            x: -0.04,
            z: 0.1,
            of_x: 6.06,
            of_z: 3.1,
        };
        let none = Wear::default();
        let file = text(&BTreeMap::from([(1, w), (2, none)]));
        let back = parse(&file);
        assert_eq!(back, BTreeMap::from([(1, w)]));

        let mut t = tool(6.06, 3.1);
        back[&1].put(&mut t);
        assert_eq!((t.x_wear, t.z_wear), (-0.04, 0.1));
        // X touched off elsewhere: only Z keeps its wear
        let mut t = tool(6.5, 3.1);
        back[&1].put(&mut t);
        assert_eq!((t.x_wear, t.z_wear), (0.0, 0.1));

        assert!(parse("T1 X0.1\nT2 Xnan Z0 of X1 Z1\nx\n\nT3 X1 Z1 X1 Z1").is_empty());
    }
}

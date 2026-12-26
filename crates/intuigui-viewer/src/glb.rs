//! The machine's shapes on their way to a phone, as one binary glTF 2.0 file (ISO/IEC
//! 12113:2022; written from Khronos' glTF 2.0 specification, clause numbers of the ISO text
//! **unverified**).
//!
//! The file holds one node for the machine, below it one node for each group that moves
//! together, and below those the parts. The numbers are millimetres in the machine's frame;
//! the machine's node turns them into glTF's metres with `+Y` up, so any glTF viewer shows
//! the machine upright. [`read`] takes the files that [`write`] makes, not every glTF file.

use egui::Color32;
use intuicam_geom::{DVec3, SurfaceMesh};
use serde::{Deserialize, Serialize};

const MAGIC: u32 = 0x4654_6C67;
const JSON: u32 = 0x4E4F_534A;
const BIN: u32 = 0x004E_4942;
const FLOAT: u32 = 5126;
const UNSIGNED_INT: u32 = 5125;
const VERTICES: u32 = 34962;
const INDICES: u32 = 34963;
const LINES: u32 = 1;
const TRIANGLES: u32 = 4;

/// One part.
#[derive(Debug, Clone, PartialEq)]
pub struct Part {
    /// Its name.
    pub name: String,
    /// Its colour.
    pub color: Color32,
    /// What is drawn of it, mm. Without normals where only triangles are known.
    pub mesh: SurfaceMesh,
}

/// Parts that move together.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Group {
    /// Its name.
    pub name: String,
    /// The parts.
    pub parts: Vec<Part>,
}

#[derive(Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Document {
    asset: Asset,
    scene: usize,
    scenes: Vec<Scene>,
    nodes: Vec<Node>,
    meshes: Vec<Mesh>,
    materials: Vec<Material>,
    accessors: Vec<Accessor>,
    buffer_views: Vec<BufferView>,
    buffers: Vec<Buffer>,
}

#[derive(Default, Serialize, Deserialize)]
struct Asset {
    version: String,
    generator: String,
}

#[derive(Serialize, Deserialize)]
struct Scene {
    nodes: Vec<usize>,
}

#[derive(Default, Serialize, Deserialize)]
struct Node {
    name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    matrix: Option<[f64; 16]>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    children: Vec<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    mesh: Option<usize>,
}

#[derive(Serialize, Deserialize)]
struct Mesh {
    primitives: Vec<Primitive>,
}

#[derive(Serialize, Deserialize)]
struct Primitive {
    attributes: Attributes,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    indices: Option<usize>,
    material: usize,
    mode: u32,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "UPPERCASE")]
struct Attributes {
    position: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    normal: Option<usize>,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Material {
    pbr_metallic_roughness: Surface,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Surface {
    base_color_factor: [f64; 4],
    metallic_factor: f64,
    roughness_factor: f64,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Accessor {
    buffer_view: usize,
    component_type: u32,
    count: usize,
    r#type: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    min: Option<[f32; 3]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    max: Option<[f32; 3]>,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct BufferView {
    buffer: usize,
    byte_offset: usize,
    byte_length: usize,
    target: u32,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Buffer {
    byte_length: usize,
}

/// glTF's colour factors are linear, ours sRGB (IEC 61966-2-1).
fn material(color: Color32) -> Material {
    let [r, g, b] = [color.r(), color.g(), color.b()].map(|c| {
        let c = f64::from(c) / 255.0;
        if c <= 0.04045 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    });
    Material {
        pbr_metallic_roughness: Surface {
            base_color_factor: [r, g, b, 1.0],
            metallic_factor: 0.0,
            roughness_factor: 0.6,
        },
    }
}

fn color(m: &Material) -> Color32 {
    let [r, g, b, _] = m.pbr_metallic_roughness.base_color_factor.map(|c| {
        let c = if c <= 0.003_130_8 {
            c * 12.92
        } else {
            1.055 * c.powf(1.0 / 2.4) - 0.055
        };
        // from 0 to 255
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let c = (c.clamp(0.0, 1.0) * 255.0).round() as u8;
        c
    });
    Color32::from_rgb(r, g, b)
}

#[derive(Default)]
struct Writer {
    doc: Document,
    bin: Vec<u8>,
    colors: Vec<Color32>,
}

impl Writer {
    fn view(&mut self, target: u32, words: impl Iterator<Item = [u8; 4]>) -> usize {
        let byte_offset = self.bin.len();
        self.bin.extend(words.flatten());
        self.doc.buffer_views.push(BufferView {
            buffer: 0,
            byte_offset,
            byte_length: self.bin.len() - byte_offset,
            target,
        });
        self.doc.buffer_views.len() - 1
    }

    fn vectors<'a>(
        &mut self,
        v: impl ExactSizeIterator<Item = &'a DVec3> + Clone,
        bounds: bool,
    ) -> usize {
        let count = v.len();
        #[allow(clippy::cast_possible_truncation)]
        let v = v.map(|p| p.to_array().map(|c| c as f32));
        let of = |start: f32, f: fn(f32, f32) -> f32| {
            v.clone().fold([start; 3], |m, p| {
                [f(m[0], p[0]), f(m[1], p[1]), f(m[2], p[2])]
            })
        };
        let (min, max) = (of(f32::INFINITY, f32::min), of(f32::NEG_INFINITY, f32::max));
        let buffer_view = self.view(VERTICES, v.flatten().map(f32::to_le_bytes));
        self.doc.accessors.push(Accessor {
            buffer_view,
            component_type: FLOAT,
            count,
            r#type: "VEC3".into(),
            min: bounds.then_some(min),
            max: bounds.then_some(max),
        });
        self.doc.accessors.len() - 1
    }

    fn material(&mut self, color: Color32) -> usize {
        self.colors
            .iter()
            .position(|c| *c == color)
            .unwrap_or_else(|| {
                self.colors.push(color);
                self.doc.materials.push(material(color));
                self.colors.len() - 1
            })
    }

    fn part(&mut self, part: &Part) -> usize {
        let m = &part.mesh;
        let material = self.material(part.color);
        let mut primitives = Vec::new();
        if !m.triangles.is_empty() {
            let position = self.vectors(m.positions.iter(), true);
            let normal = (m.normals.len() == m.positions.len())
                .then(|| self.vectors(m.normals.iter(), false));
            let words = m.triangles.iter().flatten().map(|i| i.to_le_bytes());
            let buffer_view = self.view(INDICES, words);
            self.doc.accessors.push(Accessor {
                buffer_view,
                component_type: UNSIGNED_INT,
                count: m.triangles.len() * 3,
                r#type: "SCALAR".into(),
                min: None,
                max: None,
            });
            primitives.push(Primitive {
                attributes: Attributes { position, normal },
                indices: Some(self.doc.accessors.len() - 1),
                material,
                mode: TRIANGLES,
            });
        }
        let ends: Vec<DVec3> = m
            .edges
            .iter()
            .flat_map(|e| e.windows(2).flatten().copied())
            .collect();
        if !ends.is_empty() {
            let position = self.vectors(ends.iter(), true);
            primitives.push(Primitive {
                attributes: Attributes {
                    position,
                    normal: None,
                },
                indices: None,
                material,
                mode: LINES,
            });
        }
        let mesh = (!primitives.is_empty()).then(|| {
            self.doc.meshes.push(Mesh { primitives });
            self.doc.meshes.len() - 1
        });
        self.node(Node {
            name: part.name.clone(),
            mesh,
            ..Node::default()
        })
    }

    fn node(&mut self, node: Node) -> usize {
        self.doc.nodes.push(node);
        self.doc.nodes.len() - 1
    }
}

/// Millimetres with `up` upwards and the spindle (`+Z`) to the right, to glTF's metres with
/// `+Y` up and `+X` to the right; by columns.
fn to_gltf(up: DVec3) -> [f64; 16] {
    let rows = [DVec3::Z, up, DVec3::Z.cross(up)].map(|d| (d * 1e-3).to_array());
    let mut m = [0.0; 16];
    for (r, row) in rows.iter().enumerate() {
        for (c, v) in row.iter().enumerate() {
            m[4 * c + r] = *v;
        }
    }
    m[15] = 1.0;
    m
}

/// `groups` as a file. `up` is the machine's direction that points upwards (unit length,
/// across the spindle).
pub fn write(groups: &[Group], up: DVec3) -> Vec<u8> {
    let mut w = Writer::default();
    let children: Vec<usize> = groups
        .iter()
        .map(|g| {
            let children = g.parts.iter().map(|p| w.part(p)).collect();
            w.node(Node {
                name: g.name.clone(),
                children,
                ..Node::default()
            })
        })
        .collect();
    let machine = w.node(Node {
        name: "machine".into(),
        matrix: Some(to_gltf(up)),
        children,
        ..Node::default()
    });
    w.doc.asset = Asset {
        version: "2.0".into(),
        generator: "IntuiGUI".into(),
    };
    w.doc.scenes = vec![Scene {
        nodes: vec![machine],
    }];
    w.doc.buffers = vec![Buffer {
        byte_length: w.bin.len(),
    }];
    // Numbers, texts and lists only: this cannot fail.
    let mut json = serde_json::to_vec(&w.doc).unwrap_or_default();
    json.resize(json.len().next_multiple_of(4), b' ');
    let all = 12 + 8 + json.len() + 8 + w.bin.len();
    let mut out = Vec::with_capacity(all);
    // A machine is far below glTF's 4 GiB.
    #[allow(clippy::cast_possible_truncation)]
    let word = |n: usize| (n as u32).to_le_bytes();
    out.extend(MAGIC.to_le_bytes());
    out.extend(2_u32.to_le_bytes());
    out.extend(word(all));
    out.extend(word(json.len()));
    out.extend(JSON.to_le_bytes());
    out.extend(json);
    out.extend(word(w.bin.len()));
    out.extend(BIN.to_le_bytes());
    out.extend(w.bin);
    out
}

struct Reader<'a> {
    doc: Document,
    bin: &'a [u8],
}

/// A 32-bit word at the start of `b`, and what follows.
fn word(b: &[u8]) -> Option<(u32, &[u8])> {
    let (w, rest) = b.split_first_chunk()?;
    Some((u32::from_le_bytes(*w), rest))
}

/// The next chunk, which has to be of `kind`, and what follows.
fn chunk(b: &[u8], kind: u32) -> Option<(&[u8], &[u8])> {
    let (length, b) = word(b)?;
    let (is, b) = word(b)?;
    (is == kind)
        .then(|| b.split_at_checked(length as usize))
        .flatten()
}

impl Reader<'_> {
    /// The words of an accessor with `per` of them in each element.
    fn words(&self, accessor: usize, kind: u32, per: usize) -> Option<Vec<[u8; 4]>> {
        let a = self.doc.accessors.get(accessor)?;
        let v = self.doc.buffer_views.get(a.buffer_view)?;
        let end = v.byte_offset.checked_add(v.byte_length)?;
        let (words, rest) = self.bin.get(v.byte_offset..end)?.as_chunks();
        let whole = rest.is_empty() && Some(words.len()) == a.count.checked_mul(per);
        (a.component_type == kind && whole).then(|| words.to_vec())
    }

    fn vectors(&self, accessor: usize) -> Option<Vec<DVec3>> {
        let words = self.words(accessor, FLOAT, 3)?;
        let (threes, _) = words.as_chunks::<3>();
        let all = threes
            .iter()
            .map(|p| DVec3::from(p.map(|c| f64::from(f32::from_le_bytes(c)))));
        Some(all.collect())
    }

    fn part(&self, node: usize) -> Option<Part> {
        let node = self.doc.nodes.get(node)?;
        let mut mesh = SurfaceMesh::default();
        let mut shown = Color32::GRAY;
        let primitives = match node.mesh {
            Some(m) => self.doc.meshes.get(m)?.primitives.as_slice(),
            None => &[],
        };
        for p in primitives {
            shown = color(self.doc.materials.get(p.material)?);
            let positions = self.vectors(p.attributes.position)?;
            if p.mode == LINES {
                let (pairs, _) = positions.as_chunks::<2>();
                mesh.edges = pairs.iter().map(|e| e.to_vec()).collect();
                continue;
            }
            let indices: Vec<u32> = (self.words(p.indices?, UNSIGNED_INT, 1)?.into_iter())
                .map(u32::from_le_bytes)
                .collect();
            if indices.iter().any(|i| *i as usize >= positions.len()) {
                return None;
            }
            mesh.triangles = indices.as_chunks::<3>().0.to_vec();
            if let Some(n) = p.attributes.normal {
                mesh.normals = self.vectors(n)?;
                if mesh.normals.len() != positions.len() {
                    return None;
                }
            }
            mesh.positions = positions;
        }
        Some(Part {
            name: node.name.clone(),
            color: shown,
            mesh,
        })
    }

    fn groups(&self) -> Option<Vec<Group>> {
        let node = |i: usize| self.doc.nodes.get(i);
        let machine = *self.doc.scenes.get(self.doc.scene)?.nodes.first()?;
        let groups = node(machine)?.children.iter().map(|g| {
            let g = node(*g)?;
            Some(Group {
                name: g.name.clone(),
                parts: g
                    .children
                    .iter()
                    .map(|p| self.part(*p))
                    .collect::<Option<_>>()?,
            })
        });
        groups.collect()
    }
}

/// The groups in a file that [`write`] made.
pub fn read(file: &[u8]) -> Result<Vec<Group>, String> {
    let broken = || "not a whole glTF file".to_string();
    let head = word(file).and_then(|(magic, b)| {
        let (version, b) = word(b)?;
        let (length, b) = word(b)?;
        (magic == MAGIC && version == 2 && length as usize == file.len()).then_some(b)
    });
    let (json, rest) = head.and_then(|b| chunk(b, JSON)).ok_or_else(broken)?;
    let (bin, _) = chunk(rest, BIN).ok_or_else(broken)?;
    let doc = serde_json::from_slice(json).map_err(|e| e.to_string())?;
    Reader { doc, bin }.groups().ok_or_else(broken)
}

#[cfg(test)]
mod tests {
    use super::*;
    use intuicam_geom::mesh::box_mesh;

    /// A plain box, and a triangle with normals and an edge.
    fn machine() -> Vec<Group> {
        let solid = box_mesh(DVec3::new(-1.0, -2.0, -3.0), DVec3::new(4.0, 5.0, 6.0));
        let boxed = Part {
            name: "box".into(),
            color: Color32::from_rgb(112, 132, 147),
            mesh: SurfaceMesh {
                positions: solid.positions,
                triangles: solid.triangles,
                ..SurfaceMesh::default()
            },
        };
        let corners = [DVec3::ZERO, DVec3::X * 10.0, DVec3::Y * 10.0];
        let faced = Part {
            name: "face".into(),
            color: Color32::from_rgb(3, 200, 255),
            mesh: SurfaceMesh {
                positions: corners.to_vec(),
                normals: vec![DVec3::Z; 3],
                triangles: vec![[0, 1, 2]],
                edges: vec![vec![corners[0], corners[1]], vec![corners[1], corners[2]]],
            },
        };
        vec![
            Group {
                name: "static".into(),
                parts: vec![boxed],
            },
            Group {
                name: "spindle".into(),
                parts: vec![faced.clone(), faced],
            },
        ]
    }

    // Reference: the `gltf` crate, another implementation of glTF 2.0, which also checks the
    // file against the specification's rules (`Gltf::from_slice`).
    #[test]
    fn another_reader_finds_the_same_machine() {
        let groups = machine();
        let up = DVec3::new(1.0, 1.0, 0.0).normalize();
        let file = write(&groups, up);
        let g = gltf::Gltf::from_slice(&file).unwrap_or_else(|e| panic!("{e}"));
        let blob = g.blob.as_deref().unwrap_or_else(|| panic!("no data"));
        let root = g.scenes().next().and_then(|s| s.nodes().next());
        let root = root.unwrap_or_else(|| panic!("no machine"));
        // upright: 1000 mm along `up` are 1 m of glTF's +Y, along the spindle of its +X
        let m = root.transform().matrix();
        let to = |p: DVec3| {
            let p = p.to_array().map(|v| v as f32);
            [0, 1, 2].map(|r| (0..3).map(|c| m[c][r] * p[c]).sum::<f32>())
        };
        for (p, at) in [(up, [0.0, 1.0, 0.0]), (DVec3::Z, [1.0, 0.0, 0.0])] {
            let got = to(p * 1000.0);
            assert!(got.iter().zip(at).all(|(a, b)| (a - b).abs() < 1e-6));
        }
        assert_eq!(root.children().count(), groups.len());
        for (node, group) in root.children().zip(&groups) {
            assert_eq!(node.name(), Some(group.name.as_str()));
            assert_eq!(node.children().count(), group.parts.len());
            for (node, part) in node.children().zip(&group.parts) {
                let mesh = node.mesh().unwrap_or_else(|| panic!("no mesh"));
                let mut edges = Vec::new();
                for p in mesh.primitives() {
                    let r = p.reader(|b| (b.index() == 0).then_some(blob));
                    let at = r.read_positions().unwrap_or_else(|| panic!("positions"));
                    let at: Vec<DVec3> = at.map(|p| DVec3::from(p.map(f64::from))).collect();
                    let color = p.material().pbr_metallic_roughness().base_color_factor();
                    let srgb =
                        color.map(|c| egui::ecolor::gamma_u8_from_linear_f32(c.clamp(0.0, 1.0)));
                    assert_eq!(srgb[..3], part.color.to_array()[..3]);
                    if p.mode() == gltf::mesh::Mode::Lines {
                        edges = at.chunks(2).map(<[DVec3]>::to_vec).collect();
                        continue;
                    }
                    let i = r.read_indices().unwrap_or_else(|| panic!("indices"));
                    let i: Vec<u32> = i.into_u32().collect();
                    assert_eq!(i, part.mesh.triangles.concat());
                    assert_eq!(at, part.mesh.positions);
                    let n = r.read_normals().into_iter().flatten();
                    let n: Vec<DVec3> = n.map(|p| DVec3::from(p.map(f64::from))).collect();
                    assert_eq!(n, part.mesh.normals);
                }
                assert_eq!(edges, part.mesh.edges);
            }
        }
    }

    // Reference: what was written (differential with `write`, which the test above holds
    // against another reader).
    #[test]
    fn a_file_is_read_back() {
        let groups = machine();
        assert_eq!(read(&write(&groups, DVec3::X)), Ok(groups));
    }

    // No outside reference: a file cut short or damaged is refused and never crashes.
    #[test]
    fn a_damaged_file_is_refused() {
        let file = write(&machine(), DVec3::X);
        for n in 0..file.len() {
            assert!(read(&file[..n]).is_err(), "{n}");
        }
        for i in 0..file.len() {
            let mut damaged = file.clone();
            damaged[i] ^= 0xFF;
            let _ = read(&damaged);
        }
    }
}

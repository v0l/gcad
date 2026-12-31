use super::bake::weights_in;
use super::grid::{Surface, closest_on_triangle};
use super::rig::Rig;
use super::sdf::collect_indexed;
use super::uv::edge_triangles;
use super::{Mesh, add, scale, sub};
use std::sync::Arc;

pub type Corners = [[f64; 2]; 3];

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Alpha {
    #[default]
    Opaque,
    Mask(f64),
    Blend,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Texture {
    pub name: String,
    pub mime: String,
    pub bytes: Vec<u8>,
    pub wrap: [u32; 2],
    pub mag_filter: Option<u32>,
    pub min_filter: Option<u32>,
    pub alpha: Alpha,
    pub double_sided: bool,
}

impl Texture {
    #[cfg(feature = "glb-read")]
    pub fn decoded(&self) -> Option<image::RgbaImage> {
        Some(image::load_from_memory(&self.bytes).ok()?.into_rgba8())
    }
}

pub fn wrapped(v: f64, wrap: u32) -> f64 {
    match wrap {
        CLAMP => v.clamp(0.0, 1.0),
        MIRROR => 1.0 - (v.rem_euclid(2.0) - 1.0).abs(),
        _ => v.rem_euclid(1.0),
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Map {
    pub texture: Arc<Texture>,
    pub strength: f64,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Maps {
    pub normal: Option<Map>,
    pub metal_rough: Option<Map>,
    pub occlusion: Option<Map>,
    pub glow: Option<Map>,
    pub glow_colour: [f64; 3],
}

impl Maps {
    pub fn is_empty(&self) -> bool {
        [&self.normal, &self.metal_rough, &self.occlusion, &self.glow]
            .iter()
            .all(|m| m.is_none())
            && self.glow_colour == [0.0; 3]
    }
}

pub const CLAMP: u32 = 33071;
pub const MIRROR: u32 = 33648;
pub const NEAREST: u32 = 9728;
const INWARD: f64 = 1.0e-3;
const UV_STEPS: f64 = 1_048_576.0;

fn same(a: [f64; 2], b: [f64; 2]) -> bool {
    (0..2).all(|k| (a[k] - b[k]).abs() * UV_STEPS < 2.0)
}

impl Mesh {
    pub fn has_uvs(&self) -> bool {
        !self.uvs.is_empty() && self.uvs.len() == self.triangles.len()
    }

    pub fn texture_of(&self, part: usize) -> Option<&Arc<Texture>> {
        self.textures.get(part)?.as_ref()
    }

    pub fn maps_of(&self, part: usize) -> Option<&Arc<Maps>> {
        self.maps.get(part)?.as_ref()
    }

    pub fn follow(&mut self, before: &Mesh, rig: Option<&mut Rig>) {
        self.carry_uvs(before);
        if let Some(rig) = rig {
            rig.rebind(before, self);
        }
    }

    pub fn carry_uvs(&mut self, from: &Mesh) {
        if self.maps.is_empty() {
            self.maps = from.maps.clone();
        }
        if !from.has_uvs() || self.has_uvs() {
            return;
        }
        let part_of = |mesh: &Mesh, t: [u32; 3]| mesh.labels[t[0] as usize] as usize;
        let mut uvs: Vec<Corners> = vec![[[0.0; 2]; 3]; self.triangles.len()];
        for part in 0..from.parts.len() {
            let faces: Vec<usize> = (0..from.triangles.len())
                .filter(|&f| part_of(from, from.triangles[f]) == part)
                .collect();
            let mut source = Mesh {
                positions: from.positions.clone(),
                labels: from.labels.clone(),
                triangles: faces.iter().map(|&f| from.triangles[f]).collect(),
                ..Default::default()
            };
            source.compact();
            let surface = Surface::new(&source);
            let mine: Vec<usize> = (0..self.triangles.len())
                .filter(|&f| part_of(self, self.triangles[f]) == part)
                .collect();
            let carried = collect_indexed(mine.len(), |i| {
                let corners = self.corners(self.triangles[mine[i]]);
                let middle = scale(add(add(corners[0], corners[1]), corners[2]), 1.0 / 3.0);
                corners.map(|p| {
                    let inside = add(p, scale(sub(middle, p), INWARD));
                    let Some(hit) = surface.closest(inside) else {
                        return [0.0; 2];
                    };
                    let face = hit.triangle as usize;
                    let [a, b, c] = source.corners(source.triangles[face]);
                    let w = weights_in(closest_on_triangle(p, a, b, c), a, b, c);
                    let uv = from.uvs[faces[face]];
                    [0, 1].map(|k| {
                        let v: f64 = (0..3).map(|c| w[c] * uv[c][k]).sum();
                        (v * UV_STEPS).round() / UV_STEPS
                    })
                })
            });
            for (f, uv) in mine.into_iter().zip(carried) {
                uvs[f] = uv;
            }
        }
        self.uvs = uvs;
        self.textures = from.textures.clone();
    }

    pub fn uv_islands(&self) -> Vec<u32> {
        fn root(group: &mut [u32], mut i: u32) -> u32 {
            while group[i as usize] != i {
                group[i as usize] = group[group[i as usize] as usize];
                i = group[i as usize];
            }
            i
        }
        let mut group: Vec<u32> = (0..self.triangles.len() as u32).collect();
        for ((a, b), faces) in edge_triangles(self) {
            let [f, g] = faces[..] else {
                continue;
            };
            let uv = |face: u32, vertex: u32| {
                let k = self.triangles[face as usize]
                    .iter()
                    .position(|&i| i == vertex)
                    .unwrap_or(0);
                self.uvs[face as usize][k]
            };
            if same(uv(f, a), uv(g, a)) && same(uv(f, b), uv(g, b)) {
                let (f, g) = (root(&mut group, f), root(&mut group, g));
                group[f.max(g) as usize] = f.min(g);
            }
        }
        (0..group.len() as u32)
            .map(|i| root(&mut group, i))
            .collect()
    }

    pub(crate) fn merge_uvs(&mut self, other: &Mesh, parts: &[u16]) {
        fn fill<T: Clone>(mine: &mut Vec<Option<T>>, theirs: &[Option<T>], parts: &[u16], n: usize) {
            mine.resize(n, None);
            for (part, theirs) in parts.iter().zip(theirs) {
                let slot = &mut mine[*part as usize];
                if slot.is_none() {
                    slot.clone_from(theirs);
                }
            }
        }
        if !self.maps.is_empty() || !other.maps.is_empty() {
            fill(&mut self.maps, &other.maps, parts, self.parts.len());
        }
        if !self.has_uvs() && !other.has_uvs() {
            self.uvs.clear();
            self.textures.clear();
            return;
        }
        self.uvs.resize(self.triangles.len(), Default::default());
        self.uvs.extend(&other.uvs);
        self.uvs.resize(
            self.triangles.len() + other.triangles.len(),
            Default::default(),
        );
        fill(&mut self.textures, &other.textures, parts, self.parts.len());
    }
}

pub(crate) fn flipped(uv: &Corners) -> Corners {
    [uv[0], uv[2], uv[1]]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mesh::Selection;

    fn texture() -> Arc<Texture> {
        Arc::new(Texture {
            name: "t".into(),
            mime: "image/png".into(),
            bytes: vec![1, 2, 3],
            wrap: [10497; 2],
            mag_filter: None,
            min_filter: None,
            alpha: Alpha::Opaque,
            double_sided: false,
        })
    }

    fn sheet(n: u32) -> Mesh {
        let mut mesh = Mesh {
            parts: vec!["sheet".into()],
            textures: vec![Some(texture())],
            ..Default::default()
        };
        for y in 0..=n {
            for x in 0..=n {
                mesh.positions.push([f64::from(x), f64::from(y), 0.0]);
                mesh.labels.push(0);
            }
        }
        let uv = |x: u32, y: u32, right: bool| {
            let shift = if right { 10.0 } else { 0.0 };
            [f64::from(x) / f64::from(n) + shift, f64::from(y) / f64::from(n)]
        };
        for y in 0..n {
            for x in 0..n {
                let at = |x: u32, y: u32| y * (n + 1) + x;
                let right = x >= n / 2;
                for quad in [
                    [(x, y), (x + 1, y), (x + 1, y + 1)],
                    [(x, y), (x + 1, y + 1), (x, y + 1)],
                ] {
                    mesh.triangles.push(quad.map(|(x, y)| at(x, y)));
                    mesh.uvs.push(quad.map(|(x, y)| uv(x, y, right)));
                }
            }
        }
        mesh
    }

    fn check(mesh: &Mesh, n: f64) {
        assert!(mesh.has_uvs());
        for (t, uv) in mesh.triangles.iter().zip(&mesh.uvs) {
            let corners = mesh.corners(*t);
            let right = corners.iter().map(|p| p[0]).sum::<f64>() / 3.0 > n / 2.0;
            let shift = if right { 10.0 } else { 0.0 };
            for (p, q) in corners.iter().zip(uv) {
                assert!(
                    (p[0] / n + shift - q[0]).abs() < 1.0e-5 && (p[1] / n - q[1]).abs() < 1.0e-5,
                    "{p:?} {q:?}"
                );
            }
        }
    }

    #[test]
    fn uvs_follow_refining_and_decimating_across_a_seam() {
        let before = sheet(8);
        check(&before, 8.0);
        let mut fine = before.clone();
        fine.subdivide(1);
        fine.follow(&before, None);
        assert!(fine.triangles.len() > before.triangles.len());
        check(&fine, 8.0);
        let mut coarse = fine.clone();
        let every = Selection::new(&coarse, vec![crate::mesh::Region::All], 0.0, None).unwrap();
        coarse.decimate(&every, 60);
        coarse.follow(&fine, None);
        assert!(coarse.triangles.len() < fine.triangles.len());
        check(&coarse, 8.0);
    }

    #[test]
    fn uv_islands_split_at_the_seam() {
        let mut islands = sheet(4).uv_islands();
        islands.sort_unstable();
        islands.dedup();
        assert_eq!(islands.len(), 2);
    }

    #[test]
    fn merging_and_mirroring_keep_uvs_on_their_corners() {
        let mut mesh = sheet(4);
        let plain = Mesh {
            uvs: Vec::new(),
            textures: Vec::new(),
            parts: vec!["plain".into()],
            ..sheet(2)
        };
        mesh.merge(&plain);
        assert!(mesh.has_uvs());
        assert!(mesh.texture_of(0).is_some() && mesh.texture_of(1).is_none());
        let source = sheet(4);
        let flipped = source.transformed(|p| [-p[0], p[1], p[2]], true);
        for ((t, uv), (s, want)) in flipped
            .triangles
            .iter()
            .zip(&flipped.uvs)
            .zip(source.triangles.iter().zip(&source.uvs))
        {
            for k in 0..3 {
                let j = s.iter().position(|i| *i == t[k]).unwrap();
                assert_eq!(uv[k], want[j]);
            }
        }
    }
}

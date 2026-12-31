use crate::gltf::{encoded, linear, z_up};
use crate::mesh::{Mesh, P3};
use anyhow::{Context, Result, anyhow, bail};
use gltf::buffer::Source;
use gltf::image::Source as Picture;
use gltf::mesh::Mode;
use gltf::texture::WrappingMode;
use std::collections::HashMap;

pub struct Surface {
    pub colour: [f64; 3],
    pub metal: Option<(f64, f64)>,
}

pub struct Imported {
    pub mesh: Mesh,
    pub surfaces: Vec<Surface>,
    pub unread: Vec<&'static str>,
}

type Mat = [[f64; 4]; 4];
type Influences = (Vec<[u16; 4]>, Vec<[f32; 4]>);

const IDENTITY: Mat = [
    [1.0, 0.0, 0.0, 0.0],
    [0.0, 1.0, 0.0, 0.0],
    [0.0, 0.0, 1.0, 0.0],
    [0.0, 0.0, 0.0, 1.0],
];

fn columns(m: [[f32; 4]; 4]) -> Mat {
    m.map(|c| c.map(f64::from))
}

fn product(a: &Mat, b: &Mat) -> Mat {
    std::array::from_fn(|c| std::array::from_fn(|r| (0..4).map(|k| a[k][r] * b[c][k]).sum()))
}

fn moved(m: &Mat, p: P3) -> P3 {
    std::array::from_fn(|r| m[0][r] * p[0] + m[1][r] * p[1] + m[2][r] * p[2] + m[3][r])
}

fn mirrors(m: &Mat) -> bool {
    let [a, b, c, _] = m;
    a[0] * (b[1] * c[2] - b[2] * c[1]) - b[0] * (a[1] * c[2] - a[2] * c[1])
        + c[0] * (a[1] * b[2] - a[2] * b[1])
        < 0.0
}

struct Reader<'a> {
    blob: &'a [u8],
    worlds: HashMap<usize, Mat>,
    order: Vec<usize>,
    images: HashMap<usize, Option<image::RgbaImage>>,
    mesh: Mesh,
    surfaces: Vec<Surface>,
    colours: Vec<[u8; 3]>,
    painted: bool,
    triangles: Vec<([u32; 3], u16)>,
    unread: Vec<&'static str>,
}

impl<'a> Reader<'a> {
    fn data(&self, buffer: gltf::Buffer<'_>) -> Option<&'a [u8]> {
        match buffer.source() {
            Source::Bin => Some(self.blob),
            Source::Uri(_) => None,
        }
    }

    fn note(&mut self, what: &'static str) {
        if !self.unread.contains(&what) {
            self.unread.push(what);
        }
    }

    fn walk(&mut self, node: gltf::Node<'_>, parent: &Mat) {
        let world = product(parent, &columns(node.transform().matrix()));
        self.worlds.insert(node.index(), world);
        self.order.push(node.index());
        for child in node.children() {
            self.walk(child, &world);
        }
    }

    fn joints(&self, skin: &gltf::Skin<'_>) -> Vec<Mat> {
        let mut inverse = skin
            .reader(|b| self.data(b))
            .read_inverse_bind_matrices()
            .map(|m| m.map(columns).collect::<Vec<_>>())
            .unwrap_or_default()
            .into_iter();
        skin.joints()
            .map(|joint| {
                let world = self.worlds.get(&joint.index()).unwrap_or(&IDENTITY);
                product(world, &inverse.next().unwrap_or(IDENTITY))
            })
            .collect()
    }

    fn part(&mut self, name: String) -> Result<u16> {
        let name = name.split_whitespace().collect::<Vec<_>>().join("_");
        let mut unique = name.clone();
        let mut n = 2;
        while self.mesh.parts.contains(&unique) {
            unique = format!("{name}_{n}");
            n += 1;
        }
        let part = u16::try_from(self.mesh.parts.len()).context("too many parts")?;
        self.mesh.parts.push(unique);
        Ok(part)
    }

    fn picture(&mut self, image: gltf::Image<'_>) -> Option<&image::RgbaImage> {
        let blob = self.blob;
        self.images
            .entry(image.index())
            .or_insert_with(|| {
                let Picture::View { view, .. } = image.source() else {
                    return None;
                };
                let bytes = blob.get(view.offset()..view.offset() + view.length())?;
                Some(image::load_from_memory(bytes).ok()?.into_rgba8())
            })
            .as_ref()
    }

    fn node(&mut self, node: gltf::Node<'_>) -> Result<()> {
        let Some(mesh) = node.mesh() else {
            return Ok(());
        };
        let world = self.worlds[&node.index()];
        let joints = node.skin().map(|s| self.joints(&s)).unwrap_or_default();
        if node.skin().is_some() {
            self.note("skins");
        }
        let mut welded: HashMap<[u64; 3], u32> = HashMap::new();
        for primitive in mesh.primitives() {
            let mode = primitive.mode();
            if !matches!(
                mode,
                Mode::Triangles | Mode::TriangleStrip | Mode::TriangleFan
            ) {
                self.note("points and lines");
                continue;
            }
            if primitive.morph_targets().next().is_some() {
                self.note("morph targets");
            }
            let reader = primitive.reader(|b| self.data(b));
            let positions: Vec<P3> = reader
                .read_positions()
                .ok_or_else(|| anyhow!("a primitive has no positions held in the file"))?
                .map(|p| p.map(f64::from))
                .collect();
            let indices: Vec<u32> = match reader.read_indices() {
                Some(indices) => indices.into_u32().collect(),
                None => (0..positions.len() as u32).collect(),
            };
            if indices.iter().any(|&i| i as usize >= positions.len()) {
                bail!("an index points past the last position");
            }
            let skinned: Option<Influences> = reader
                .read_joints(0)
                .zip(reader.read_weights(0))
                .filter(|_| !joints.is_empty())
                .map(|(j, w)| (j.into_u16().collect(), w.into_f32().collect()));
            let material = primitive.material();
            let pbr = material.pbr_metallic_roughness();
            let factor = pbr.base_color_factor().map(f64::from);
            let vertex: Option<Vec<[f32; 4]>> =
                reader.read_colors(0).map(|c| c.into_rgba_f32().collect());
            let texture = pbr.base_color_texture();
            let uvs: Option<Vec<[f32; 2]>> = texture
                .as_ref()
                .and_then(|t| reader.read_tex_coords(t.tex_coord()))
                .map(|uv| uv.into_f32().collect());
            let own = material
                .name()
                .map(|name| {
                    [node.name(), mesh.name()]
                        .into_iter()
                        .flatten()
                        .find_map(|owner| name.strip_prefix(owner)?.strip_prefix('.'))
                        .unwrap_or(name)
                })
                .or(mesh.name())
                .or(node.name())
                .unwrap_or("mesh")
                .to_string();
            let part = self.part(own)?;
            let (metal, rough) = (pbr.metallic_factor(), pbr.roughness_factor());
            self.surfaces.push(Surface {
                colour: [0, 1, 2].map(|k| encoded(factor[k])),
                metal: (metal > 0.0 && (metal, rough) != (1.0, 1.0))
                    .then(|| (f64::from(metal), f64::from(rough))),
            });
            let sampler = texture.as_ref().map(|t| t.texture().sampler());
            let picture = match (&texture, &uvs) {
                (Some(t), Some(_)) => self.picture(t.texture().source()).cloned(),
                _ => None,
            };
            if texture.is_some() {
                self.note(match picture {
                    Some(_) => "UVs (textures were sampled to vertex colours)",
                    None => "textures",
                });
            }
            self.painted |= vertex.is_some() || picture.is_some();
            let mut ids = Vec::with_capacity(positions.len());
            for (i, &p) in positions.iter().enumerate() {
                let posed = match &skinned {
                    Some((j, w)) => {
                        let (Some(j), Some(w)) = (j.get(i), w.get(i)) else {
                            bail!("skin weights are shorter than the positions");
                        };
                        let total: f64 = w.iter().map(|&w| f64::from(w)).sum();
                        let mut sum = [0.0; 3];
                        for k in 0..4 {
                            if w[k] > 0.0 && total > 0.0 {
                                let joint = joints
                                    .get(j[k] as usize)
                                    .ok_or_else(|| anyhow!("a vertex names a missing joint"))?;
                                let q = moved(joint, p);
                                for axis in 0..3 {
                                    sum[axis] += q[axis] * f64::from(w[k]) / total;
                                }
                            }
                        }
                        sum
                    }
                    None => moved(&world, p),
                };
                let at = z_up(posed);
                let next = u32::try_from(self.mesh.positions.len()).context("too many vertices")?;
                let id = *welded
                    .entry(at.map(|v| (v + 0.0).to_bits()))
                    .or_insert(next);
                if id == next {
                    let mut colour = factor;
                    if let Some(c) = vertex.as_ref().and_then(|v| v.get(i)) {
                        for k in 0..3 {
                            colour[k] *= f64::from(c[k]);
                        }
                    }
                    if let (Some(image), Some(sampler), Some(uv)) =
                        (&picture, &sampler, uvs.as_ref().and_then(|u| u.get(i)))
                    {
                        let texel = sample(image, *uv, sampler.wrap_s(), sampler.wrap_t());
                        for k in 0..3 {
                            colour[k] *= linear(f64::from(texel[k]) / 255.0);
                        }
                    }
                    self.mesh.positions.push(at);
                    self.colours
                        .push([0, 1, 2].map(|k| (encoded(colour[k]) * 255.0).round() as u8));
                }
                ids.push(id);
            }
            let flip = skinned.is_none() && mirrors(&world);
            let corners: Vec<[u32; 3]> = match mode {
                Mode::Triangles => indices
                    .as_chunks::<3>()
                    .0
                    .to_vec(),
                Mode::TriangleStrip => indices
                    .windows(3)
                    .enumerate()
                    .map(|(n, t)| [t[n % 2], t[1 - n % 2], t[2]])
                    .collect(),
                _ => indices
                    .windows(2)
                    .skip(1)
                    .map(|t| [indices[0], t[0], t[1]])
                    .collect(),
            };
            for t in corners {
                let [a, b, c] = t.map(|i| ids[i as usize]);
                if a != b && b != c && c != a {
                    let t = if flip { [a, c, b] } else { [a, b, c] };
                    self.triangles.push((t, part));
                }
            }
        }
        Ok(())
    }

    fn label(&mut self) {
        let mut labels: Vec<Option<u16>> = vec![None; self.mesh.positions.len()];
        let mut copies: HashMap<(u32, u16), u32> = HashMap::new();
        for (t, part) in &mut self.triangles {
            if let Some(free) = t
                .iter()
                .position(|&i| labels[i as usize].is_none_or(|l| l == *part))
            {
                t.rotate_left(free);
            }
            let first = t[0] as usize;
            match labels[first] {
                None => labels[first] = Some(*part),
                Some(other) if other != *part => {
                    t[0] = *copies.entry((t[0], *part)).or_insert_with(|| {
                        self.mesh.positions.push(self.mesh.positions[first]);
                        self.colours.push(self.colours[first]);
                        labels.push(Some(*part));
                        labels.len() as u32 - 1
                    });
                }
                Some(_) => {}
            }
        }
        for (t, part) in &self.triangles {
            for &i in t {
                labels[i as usize].get_or_insert(*part);
            }
        }
        self.mesh.labels = labels.into_iter().map(Option::unwrap_or_default).collect();
        self.mesh.triangles = self.triangles.iter().map(|(t, _)| *t).collect();
    }
}

fn sample(image: &image::RgbaImage, uv: [f32; 2], s: WrappingMode, t: WrappingMode) -> [u8; 4] {
    let texel = |v: f32, wrap: WrappingMode, size: u32| {
        let v = f64::from(v);
        let v = match wrap {
            WrappingMode::ClampToEdge => v.clamp(0.0, 1.0),
            WrappingMode::Repeat => v.rem_euclid(1.0),
            WrappingMode::MirroredRepeat => 1.0 - (v.rem_euclid(2.0) - 1.0).abs(),
        };
        ((v * f64::from(size)) as u32).min(size - 1)
    };
    image
        .get_pixel(
            texel(uv[0], s, image.width()),
            texel(uv[1], t, image.height()),
        )
        .0
}

pub fn read_glb(bytes: &[u8]) -> Result<Imported> {
    let file = gltf::Gltf::from_slice(bytes).context("not a readable GLB")?;
    let mut reader = Reader {
        blob: file.blob.as_deref().unwrap_or_default(),
        worlds: HashMap::new(),
        order: Vec::new(),
        images: HashMap::new(),
        mesh: Mesh::default(),
        surfaces: Vec::new(),
        colours: Vec::new(),
        painted: false,
        triangles: Vec::new(),
        unread: Vec::new(),
    };
    let scene = file
        .default_scene()
        .or_else(|| file.scenes().next())
        .ok_or_else(|| anyhow!("the GLB has no scene"))?;
    for node in scene.nodes() {
        reader.walk(node, &IDENTITY);
    }
    if file.animations().next().is_some() {
        reader.note("clips");
    }
    let nodes: Vec<_> = file.nodes().collect();
    for index in reader.order.clone() {
        reader.node(nodes[index].clone())?;
    }
    reader.label();
    if reader.mesh.triangles.is_empty() {
        bail!("the GLB has no triangles held in the file");
    }
    if reader.painted {
        reader.mesh.vertex_colours = reader.colours;
    }
    Ok(Imported {
        mesh: reader.mesh,
        surfaces: reader.surfaces,
        unread: reader.unread,
    })
}

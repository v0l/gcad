use crate::gltf::{encoded, linear, z_up};
use crate::gltf_skeleton::{Skeleton, Tree, mirrors, moved, turned, unique};
use crate::mesh::rig::{Morph, Rig, Weights, trim};
use crate::mesh::texture::{Alpha, Corners, Map, Maps, Texture, flipped};
use crate::mesh::{Mesh, P3};
use anyhow::{Context, Result, anyhow, bail};
use gltf::buffer::Source;
use gltf::image::Source as Picture;
use gltf::material::AlphaMode;
use gltf::mesh::Mode;
use gltf::texture::WrappingMode;
use std::collections::HashMap;
use std::sync::Arc;

pub struct Surface {
    pub colour: [f64; 3],
    pub metal: Option<(f64, f64)>,
}

pub struct Imported {
    pub mesh: Mesh,
    pub surfaces: Vec<Surface>,
    pub rig: Rig,
    pub unread: Vec<&'static str>,
}

type Influences = Vec<(Vec<[u16; 4]>, Vec<[f32; 4]>)>;

#[derive(Clone, Copy, PartialEq)]
struct Layout {
    set: u32,
    offset: [f32; 2],
    rotation: f32,
    scale: [f32; 2],
}

impl Layout {
    fn plain(set: u32) -> Layout {
        Layout {
            set,
            offset: [0.0; 2],
            rotation: 0.0,
            scale: [1.0; 2],
        }
    }

    fn of(info: &gltf::texture::Info<'_>) -> Layout {
        match info.texture_transform() {
            None => Layout::plain(info.tex_coord()),
            Some(by) => Layout {
                set: by.tex_coord().unwrap_or(info.tex_coord()),
                offset: by.offset(),
                rotation: by.rotation(),
                scale: by.scale(),
            },
        }
    }

    fn extended(set: u32, transform: Option<&serde_json::Value>) -> Layout {
        let mut out = Layout::plain(set);
        let Some(by) = transform else {
            return out;
        };
        let read = |key: &str| by.get(key).cloned().unwrap_or_default();
        out.set = serde_json::from_value(read("texCoord")).unwrap_or(out.set);
        out.offset = serde_json::from_value(read("offset")).unwrap_or(out.offset);
        out.rotation = serde_json::from_value(read("rotation")).unwrap_or(out.rotation);
        out.scale = serde_json::from_value(read("scale")).unwrap_or(out.scale);
        out
    }

    fn place(&self, uv: [f32; 2]) -> [f32; 2] {
        let (sin, cos) = self.rotation.sin_cos();
        let [u, v] = [0, 1].map(|k| uv[k] * self.scale[k]);
        let [x, y] = self.offset;
        [cos * u + sin * v + x, cos * v - sin * u + y]
    }
}

type Slot<'a> = Option<(gltf::Texture<'a>, Layout, f64)>;

fn slots<'a>(material: &gltf::Material<'a>) -> [Slot<'a>; 4] {
    let info = |i: gltf::texture::Info<'a>| (i.texture(), Layout::of(&i), 1.0);
    const TRANSFORM: &str = "KHR_texture_transform";
    [
        material.normal_texture().map(|t| {
            let layout = Layout::extended(t.tex_coord(), t.extension_value(TRANSFORM));
            (t.texture(), layout, f64::from(t.scale()))
        }),
        material
            .pbr_metallic_roughness()
            .metallic_roughness_texture()
            .map(info),
        material.occlusion_texture().map(|t| {
            let layout = Layout::extended(t.tex_coord(), t.extension_value(TRANSFORM));
            (t.texture(), layout, f64::from(t.strength()))
        }),
        material.emissive_texture().map(info),
    ]
}

struct Reader<'a> {
    blob: &'a [u8],
    tree: Tree,
    skeleton: Skeleton,
    skin: Weights,
    morphs: Vec<Morph>,
    morph_of: HashMap<(usize, usize), usize>,
    textures: HashMap<(usize, Option<usize>), Arc<Texture>>,
    images: HashMap<usize, Option<image::RgbaImage>>,
    mesh: Mesh,
    surfaces: Vec<Surface>,
    colours: Vec<[u8; 3]>,
    painted: bool,
    triangles: Vec<([u32; 3], u16, Corners)>,
    mapped: bool,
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

    fn morphs_of(&mut self, node: &gltf::Node<'_>, mesh: &gltf::Mesh<'_>) -> Vec<usize> {
        let count = mesh
            .primitives()
            .map(|p| p.morph_targets().count())
            .max()
            .unwrap_or(0);
        let named: Vec<String> = mesh
            .extras()
            .as_ref()
            .and_then(|raw| serde_json::from_str::<serde_json::Value>(raw.get()).ok())
            .and_then(|extras| serde_json::from_value(extras["targetNames"].clone()).ok())
            .unwrap_or_default();
        let weights = node.weights().or(mesh.weights()).unwrap_or_default();
        (0..count)
            .map(|i| {
                let name = named
                    .get(i)
                    .cloned()
                    .unwrap_or_else(|| format!("morph_{}", i + 1));
                let name = unique(&name, |n| self.morphs.iter().any(|m| m.name == n));
                let index = self.morphs.len();
                self.morphs.push(Morph {
                    name,
                    weight: weights.get(i).copied().map_or(0.0, f64::from),
                    delta: vec![[0.0; 3]; self.mesh.positions.len()],
                });
                self.morph_of.insert((node.index(), i), index);
                index
            })
            .collect()
    }

    fn texture(
        &mut self,
        texture: &gltf::Texture<'_>,
        material: Option<&gltf::Material<'_>>,
    ) -> Option<Arc<Texture>> {
        let key = (texture.index(), material.and_then(|m| m.index()));
        if let Some(kept) = self.textures.get(&key) {
            return Some(kept.clone());
        }
        let image = texture.source();
        let Picture::View { view, mime_type } = image.source() else {
            return None;
        };
        let bytes = self
            .data(view.buffer())?
            .get(view.offset()..view.offset() + view.length())?;
        let sampler = texture.sampler();
        let kept = Arc::new(Texture {
            name: image
                .name()
                .or(texture.name())
                .or(material.and_then(|m| m.name()))
                .unwrap_or("texture")
                .to_string(),
            mime: mime_type.to_string(),
            bytes: bytes.to_vec(),
            wrap: [sampler.wrap_s(), sampler.wrap_t()].map(|w| w.as_gl_enum()),
            mag_filter: sampler.mag_filter().map(|f| f.as_gl_enum()),
            min_filter: sampler.min_filter().map(|f| f.as_gl_enum()),
            alpha: material.map_or(Alpha::Opaque, |m| match m.alpha_mode() {
                AlphaMode::Opaque => Alpha::Opaque,
                AlphaMode::Mask => Alpha::Mask(m.alpha_cutoff().map_or(0.5, f64::from)),
                AlphaMode::Blend => Alpha::Blend,
            }),
            double_sided: material.is_some_and(|m| m.double_sided()),
        });
        self.textures.insert(key, kept.clone());
        Some(kept)
    }

    fn maps(
        &mut self,
        material: &gltf::Material<'_>,
        slots: [Slot<'_>; 4],
        layout: Layout,
        mapped: bool,
    ) -> Option<Arc<Maps>> {
        let [normal, metal_rough, occlusion, glow] = slots.map(|slot| {
            let (texture, own, strength) = slot?;
            if own != layout {
                self.note("maps with their own UVs");
                return None;
            }
            let kept = self.texture(&texture, None).filter(|_| mapped);
            if kept.is_none() {
                self.note("textures");
            }
            kept.map(|texture| Map { texture, strength })
        });
        let power = material.emissive_strength().unwrap_or(1.0);
        let maps = Maps {
            glow_colour: if glow.is_none() && material.emissive_texture().is_some() {
                [0.0; 3]
            } else {
                material.emissive_factor().map(|c| f64::from(c * power))
            },
            normal,
            metal_rough,
            occlusion,
            glow,
        };
        (!maps.is_empty()).then(|| Arc::new(maps))
    }

    fn part(&mut self, name: String) -> Result<u16> {
        let name = unique(&name, |n| self.mesh.parts.iter().any(|p| p == n));
        let part = u16::try_from(self.mesh.parts.len()).context("too many parts")?;
        self.mesh.parts.push(name);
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
        let placed = self.skeleton.place(&node, &self.tree);
        let morphs = self.morphs_of(&node, &mesh);
        let mut welded: HashMap<Vec<u64>, u32> = HashMap::new();
        for primitive in mesh.primitives() {
            let mode = primitive.mode();
            if !matches!(
                mode,
                Mode::Triangles | Mode::TriangleStrip | Mode::TriangleFan
            ) {
                self.note("points and lines");
                continue;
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
            let influences: Influences = (0..)
                .map_while(|set| reader.read_joints(set).zip(reader.read_weights(set)))
                .filter(|_| node.skin().is_some())
                .map(|(j, w)| (j.into_u16().collect(), w.into_f32().collect()))
                .collect();
            let shapes: Vec<Option<Vec<P3>>> = reader
                .read_morph_targets()
                .map(|(p, _, _)| p.map(|p| p.map(|d| d.map(f64::from)).collect()))
                .collect();
            let material = primitive.material();
            let pbr = material.pbr_metallic_roughness();
            let factor = pbr.base_color_factor().map(f64::from);
            let vertex: Option<Vec<[f32; 4]>> =
                reader.read_colors(0).map(|c| c.into_rgba_f32().collect());
            let texture = pbr.base_color_texture();
            let slots = slots(&material);
            let layout = texture
                .as_ref()
                .map(Layout::of)
                .or(slots.iter().flatten().map(|slot| slot.1).next())
                .unwrap_or(Layout::plain(0));
            let uvs: Option<Vec<[f32; 2]>> = reader
                .read_tex_coords(layout.set)
                .map(|uv| uv.into_f32().map(|uv| layout.place(uv)).collect());
            if uvs.as_ref().is_some_and(|uv| uv.len() < positions.len()) {
                bail!("the UVs are shorter than the positions");
            }
            self.mapped |= uvs.is_some();
            let maps = self.maps(&material, slots, layout, uvs.is_some());
            let metal_mapped = maps.as_ref().is_some_and(|m| m.metal_rough.is_some());
            self.mesh.maps.push(maps);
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
                metal: (metal_mapped || metal > 0.0 && (metal, rough) != (1.0, 1.0))
                    .then(|| (f64::from(metal), f64::from(rough))),
            });
            let kept = match (&texture, &uvs) {
                (Some(t), Some(_)) => self.texture(&t.texture(), Some(&material)),
                _ => None,
            };
            if texture.is_some() && kept.is_none() {
                self.note("textures");
            }
            self.mesh.textures.push(kept);
            let sampler = texture.as_ref().map(|t| t.texture().sampler());
            let picture = match (&texture, &uvs) {
                (Some(t), Some(_)) => self.picture(t.texture().source()).cloned(),
                _ => None,
            };
            self.painted |= vertex.is_some() || picture.is_some();
            let mut ids = Vec::with_capacity(positions.len());
            for (i, &p) in positions.iter().enumerate() {
                let mut held: Vec<(usize, f64)> = Vec::new();
                for (j, w) in &influences {
                    let (Some(j), Some(w)) = (j.get(i), w.get(i)) else {
                        bail!("skin weights are shorter than the positions");
                    };
                    for (j, w) in j.iter().zip(w).filter(|(_, w)| **w > 0.0) {
                        let bone = *placed
                            .bones
                            .get(*j as usize)
                            .ok_or_else(|| anyhow!("a vertex names a missing joint"))?;
                        match held.iter_mut().find(|(b, _)| *b == bone) {
                            Some((_, sum)) => *sum += f64::from(*w),
                            None => held.push((bone, f64::from(*w))),
                        }
                    }
                }
                if held.is_empty() {
                    held.extend(placed.bones.first().map(|&b| (b, 1.0)));
                }
                let held = trim(held);
                let mut deltas = Vec::with_capacity(morphs.len());
                for m in 0..morphs.len() {
                    let d = match shapes.get(m).and_then(Option::as_ref) {
                        Some(shape) => *shape
                            .get(i)
                            .ok_or_else(|| anyhow!("a morph target is shorter than the mesh"))?,
                        None => [0.0; 3],
                    };
                    deltas.push(z_up(turned(&placed.into, d)));
                }
                let at = z_up(moved(&placed.into, p));
                let next = u32::try_from(self.mesh.positions.len()).context("too many vertices")?;
                let key: Vec<u64> = at
                    .iter()
                    .chain(deltas.iter().flatten())
                    .map(|v| (v + 0.0).to_bits())
                    .chain(held.iter().flat_map(|(b, w)| [*b as u64, w.to_bits()]))
                    .collect();
                let id = *welded.entry(key).or_insert(next);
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
                    self.skin.push(held);
                    for morph in &mut self.morphs {
                        morph.delta.push([0.0; 3]);
                    }
                    for (&m, d) in morphs.iter().zip(&deltas) {
                        self.morphs[m].delta[next as usize] = *d;
                    }
                    self.colours
                        .push([0, 1, 2].map(|k| (encoded(colour[k]) * 255.0).round() as u8));
                }
                ids.push(id);
            }
            let flip = mirrors(&placed.into);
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
                let uv = t.map(|i| {
                    uvs.as_ref()
                        .map_or([0.0; 2], |uv| uv[i as usize].map(f64::from))
                });
                let [a, b, c] = t.map(|i| ids[i as usize]);
                if a != b && b != c && c != a {
                    self.triangles.push(if flip {
                        ([a, c, b], part, flipped(&uv))
                    } else {
                        ([a, b, c], part, uv)
                    });
                }
            }
        }
        Ok(())
    }

    fn label(&mut self) {
        let mut labels: Vec<Option<u16>> = vec![None; self.mesh.positions.len()];
        let mut copies: HashMap<(u32, u16), u32> = HashMap::new();
        for (t, part, uv) in &mut self.triangles {
            if let Some(free) = t
                .iter()
                .position(|&i| labels[i as usize].is_none_or(|l| l == *part))
            {
                t.rotate_left(free);
                uv.rotate_left(free);
            }
            let first = t[0] as usize;
            match labels[first] {
                None => labels[first] = Some(*part),
                Some(other) if other != *part => {
                    t[0] = *copies.entry((t[0], *part)).or_insert_with(|| {
                        self.mesh.positions.push(self.mesh.positions[first]);
                        self.colours.push(self.colours[first]);
                        self.skin.push(self.skin[first].clone());
                        for morph in &mut self.morphs {
                            morph.delta.push(morph.delta[first]);
                        }
                        labels.push(Some(*part));
                        labels.len() as u32 - 1
                    });
                }
                Some(_) => {}
            }
        }
        for (t, part, _) in &self.triangles {
            for &i in t {
                labels[i as usize].get_or_insert(*part);
            }
        }
        self.mesh.labels = labels.into_iter().map(Option::unwrap_or_default).collect();
        self.mesh.triangles = self.triangles.iter().map(|(t, ..)| *t).collect();
        if self.mapped {
            self.mesh.uvs = self.triangles.iter().map(|(_, _, uv)| *uv).collect();
        } else {
            self.mesh.textures.clear();
        }
        if self.mesh.maps.iter().all(Option::is_none) {
            self.mesh.maps.clear();
        }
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
    let blob = file.blob.as_deref().unwrap_or_default();
    let scene = file
        .default_scene()
        .or_else(|| file.scenes().next())
        .ok_or_else(|| anyhow!("the GLB has no scene"))?;
    let tree = Tree::of(&file, &scene);
    let mut reader = Reader {
        blob,
        skeleton: Skeleton::read(&file, &tree, blob),
        tree,
        skin: Vec::new(),
        morphs: Vec::new(),
        morph_of: HashMap::new(),
        textures: HashMap::new(),
        mapped: false,
        images: HashMap::new(),
        mesh: Mesh::default(),
        surfaces: Vec::new(),
        colours: Vec::new(),
        painted: false,
        triangles: Vec::new(),
        unread: Vec::new(),
    };
    let nodes: Vec<_> = file.nodes().collect();
    for index in reader.tree.drawn.clone() {
        reader.node(nodes[index].clone())?;
    }
    reader.label();
    if reader.mesh.triangles.is_empty() {
        bail!("the GLB has no triangles held in the file");
    }
    if reader.skeleton.flat {
        reader.note("joint scales");
    }
    let morph_of = std::mem::take(&mut reader.morph_of);
    for what in reader.skeleton.clips(&file, blob, &morph_of)? {
        reader.note(what);
    }
    if reader.painted {
        reader.mesh.vertex_colours = reader.colours;
    }
    let mut rig = std::mem::take(&mut reader.skeleton.rig);
    if !rig.is_empty() {
        rig.morphs = reader.morphs;
        rig.skin = Some(reader.skin);
    }
    Ok(Imported {
        mesh: reader.mesh,
        surfaces: reader.surfaces,
        rig,
        unread: reader.unread,
    })
}

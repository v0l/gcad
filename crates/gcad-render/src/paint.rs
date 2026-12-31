use gcad_mesh::gltf::{encoded, linear};
use gcad_mesh::interp::Shine;
use gcad_mesh::mesh::Mesh;
use gcad_mesh::mesh::texture::{Alpha, Map, NEAREST, Texture, wrapped};
use image::RgbaImage;
use monstertruck::modeling::*;
use std::collections::HashMap;
use std::sync::Arc;

pub struct Picture {
    image: RgbaImage,
    wrap: [u32; 2],
    nearest: bool,
}

impl Picture {
    fn at(&self, uv: [f64; 2]) -> [f64; 4] {
        let size = [self.image.width(), self.image.height()];
        let texel = |step: [f64; 2]| {
            let [x, y] = [0, 1].map(|k| {
                let n = f64::from(size[k]);
                let v = wrapped(uv[k] + step[k] / n, self.wrap[k]);
                ((v * n) as u32).min(size[k] - 1)
            });
            self.image.get_pixel(x, y).0.map(|c| f64::from(c) / 255.0)
        };
        if self.nearest {
            return texel([0.0; 2]);
        }
        let share = [0, 1].map(|k| (uv[k] * f64::from(size[k]) - 0.5).rem_euclid(1.0));
        let mut out = [0.0; 4];
        for (x, across) in [(-0.5, 1.0 - share[0]), (0.5, share[0])] {
            for (y, down) in [(-0.5, 1.0 - share[1]), (0.5, share[1])] {
                let c = texel([x, y]);
                (0..4).for_each(|k| out[k] += c[k] * across * down);
            }
        }
        out
    }
}

type Slot = Option<(Arc<Picture>, f64)>;

pub struct Paint {
    colour: Option<Arc<Picture>>,
    alpha: Alpha,
    normal: Slot,
    metal_rough: Slot,
    occlusion: Slot,
    glow: Slot,
    glow_colour: [f64; 3],
}

pub struct Touch {
    pub tint: [f64; 3],
    pub normal: Vector3,
    pub shine: Shine,
    pub shade: f64,
    pub glow: [f64; 3],
}

#[derive(Clone, Copy)]
pub struct Wrapped<'a> {
    pub paint: &'a Paint,
    pub uvs: [[f64; 2]; 3],
    pub along: [Vector3; 2],
}

pub fn directions(p: [Point3; 3], uv: [[f64; 2]; 3]) -> [Vector3; 2] {
    let (e, f) = (p[1] - p[0], p[2] - p[0]);
    let [a, b] = [1, 2].map(|i| [0, 1].map(|k| uv[i][k] - uv[0][k]));
    let det = a[0] * b[1] - b[0] * a[1];
    if det == 0.0 {
        return [Vector3::zero(); 2];
    }
    [(e * b[1] - f * a[1]) / det, (f * a[0] - e * b[0]) / det]
}

fn bent(normal: Vector3, along: [Vector3; 2], bump: [f64; 4], strength: f64) -> Vector3 {
    let flat = |v: Vector3| v - normal * normal.dot(v);
    let t = flat(along[0]);
    if t.magnitude2() == 0.0 {
        return normal;
    }
    let t = t.normalize();
    let up = normal.cross(t);
    let up = if up.dot(along[1]) > 0.0 { -up } else { up };
    let [x, y, z] = [0, 1, 2].map(|k| bump[k] * 2.0 - 1.0);
    let out = t * (x * strength) + up * (y * strength) + normal * z;
    if out.magnitude2() > 0.0 {
        out.normalize()
    } else {
        normal
    }
}

impl Wrapped<'_> {
    pub fn touch(
        &self,
        w: [f64; 3],
        tint: [f64; 3],
        normal: Vector3,
        shine: Shine,
    ) -> Option<Touch> {
        let paint = self.paint;
        let uv = [0, 1].map(|k| (0..3).map(|i| w[i] * self.uvs[i][k]).sum());
        let read = |slot: &Slot| slot.as_ref().map(|(p, strength)| (p.at(uv), *strength));
        let mut out = Touch {
            tint,
            normal,
            shine,
            shade: 1.0,
            glow: paint.glow_colour,
        };
        if let Some(colour) = &paint.colour {
            let texel = colour.at(uv);
            let least = match paint.alpha {
                Alpha::Opaque => 0.0,
                Alpha::Mask(cutoff) => cutoff,
                Alpha::Blend => 0.5,
            };
            if texel[3] < least {
                return None;
            }
            out.tint = [0, 1, 2].map(|k| encoded(linear(shine.base[k]) * linear(texel[k])));
        }
        if let Some((bump, strength)) = read(&paint.normal) {
            out.normal = bent(normal, self.along, bump, strength);
        }
        if let Some((texel, _)) = read(&paint.metal_rough) {
            out.shine.rough *= texel[1];
            out.shine.metal *= texel[2];
        }
        if let Some((texel, strength)) = read(&paint.occlusion) {
            out.shade = 1.0 + strength * (texel[0] - 1.0);
        }
        if let Some((texel, _)) = read(&paint.glow) {
            (0..3).for_each(|k| out.glow[k] *= linear(texel[k]));
        }
        out.glow = out.glow.map(encoded);
        Some(out)
    }
}

#[derive(Default)]
pub struct Gallery {

    pictures: HashMap<*const Texture, Option<Arc<Picture>>>,
}

impl Gallery {
    fn picture(&mut self, texture: &Arc<Texture>) -> Option<Arc<Picture>> {
        self.pictures
            .entry(Arc::as_ptr(texture))
            .or_insert_with(|| {
                Some(Arc::new(Picture {
                    image: texture.decoded()?,
                    wrap: texture.wrap,
                    nearest: texture.mag_filter == Some(NEAREST),
                }))
            })
            .clone()
    }

    pub fn paint(&mut self, mesh: &Mesh, part: usize) -> Option<Paint> {
        if !mesh.has_uvs() {
            return None;
        }
        let texture = mesh.texture_of(part);
        let maps = mesh.maps_of(part).cloned().unwrap_or_default();
        let mut slot = |map: &Option<Map>| {
            let map = map.as_ref()?;
            Some((self.picture(&map.texture)?, map.strength))
        };
        let paint = Paint {
            normal: slot(&maps.normal),
            metal_rough: slot(&maps.metal_rough),
            occlusion: slot(&maps.occlusion),
            glow: slot(&maps.glow),
            glow_colour: maps.glow_colour,
            colour: texture.and_then(|t| self.picture(t)),
            alpha: texture.map_or(Alpha::Opaque, |t| t.alpha),
        };
        let drawn = paint.colour.is_some() || !maps.is_empty();
        drawn.then_some(paint)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texture(pixels: &[[u8; 4]], alpha: Alpha) -> Arc<Texture> {
        let image = RgbaImage::from_fn(pixels.len() as u32, 1, |x, _| image::Rgba(pixels[x as usize]));
        let mut png = std::io::Cursor::new(Vec::new());
        image.write_to(&mut png, image::ImageFormat::Png).unwrap();
        Arc::new(Texture {
            name: "t".into(),
            mime: "image/png".into(),
            bytes: png.into_inner(),
            wrap: [10497; 2],
            mag_filter: Some(NEAREST),
            min_filter: None,
            alpha,
            double_sided: false,
        })
    }

    fn touched(texture_: Option<Arc<Texture>>, maps: gcad_mesh::mesh::texture::Maps) -> Option<Touch> {
        let uvs = [[0.25, 0.5], [0.75, 0.5], [0.25, 0.9]];
        let points = [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, -1.0, 0.0]];
        let mesh = Mesh {
            positions: points.to_vec(),
            triangles: vec![[0, 1, 2]],
            labels: vec![0; 3],
            parts: vec!["p".into()],
            uvs: vec![uvs],
            textures: vec![texture_],
            maps: vec![Some(Arc::new(maps))],
            ..Default::default()
        };
        let paint = Gallery::default().paint(&mesh, 0).unwrap();
        let along = directions(points.map(|p| Point3::new(p[0], p[1], p[2])), uvs);
        let cover = Wrapped { paint: &paint, uvs, along };
        let shine = Shine { metal: 1.0, ..Default::default() };
        cover.touch([0.0, 1.0, 0.0], [0.5; 3], Vector3::unit_z(), shine)
    }

    fn map(pixel: [u8; 4], strength: f64) -> Option<Map> {
        Some(Map { texture: texture(&[pixel], Alpha::Opaque), strength })
    }

    #[test]
    fn a_picture_gives_its_own_texel_and_masks_its_holes() {
        let two = |a, alpha| Some(texture(&[[255, 0, 0, 255], [0, 0, 255, a]], alpha));
        let blue = touched(two(255, Alpha::Opaque), Default::default()).unwrap();
        assert!(blue.tint[2] > 0.99 && blue.tint[0] < 0.01, "{:?}", blue.tint);
        assert!(touched(two(10, Alpha::Mask(0.5)), Default::default()).is_none());
        assert!(touched(two(10, Alpha::Opaque), Default::default()).is_some());
    }

    #[test]
    fn directions_follow_turned_and_mirrored_uvs() {
        let points = [[0.0, 0.0], [2.0, 0.5], [0.3, 1.0]];
        for (u, v) in [([0.6, 0.8], [-0.8, 0.6]), ([0.0, 1.0], [1.0, 0.0]), ([-1.0, 0.0], [0.0, 1.0])] {
            let uvs = points.map(|p| [p[0] * u[0] + p[1] * u[1], p[0] * v[0] + p[1] * v[1]]);
            let got = directions(points.map(|p| Point3::new(p[0], p[1], 0.0)), uvs);
            for (got, want) in got.into_iter().zip([u, v]) {
                let off = got - Vector3::new(want[0], want[1], 0.0);
                assert!(off.magnitude() < 1.0e-9, "{u:?} {v:?}: {got:?}");
            }
        }
    }

    #[test]
    fn the_maps_bend_dull_shade_and_glow() {
        let maps = gcad_mesh::mesh::texture::Maps {
            normal: map([128, 255, 128, 255], 1.0),
            metal_rough: map([0, 51, 102, 255], 1.0),
            occlusion: map([0, 0, 0, 255], 0.25),
            glow: map([255, 255, 0, 255], 1.0),
            glow_colour: [1.0, 0.0, 1.0],
        };
        let got = touched(None, maps).unwrap();
        assert!(got.normal.y > 0.99, "green points up the picture: {:?}", got.normal);
        assert!((got.shine.rough - 0.2).abs() < 1.0e-9 && (got.shine.metal - 0.4).abs() < 1.0e-9);
        assert!((got.shade - 0.75).abs() < 1.0e-9);
        assert!(got.glow[0] > 0.99 && got.glow[1] == 0.0 && got.glow[2] == 0.0);
        assert_eq!(got.tint, [0.5; 3]);
    }
}

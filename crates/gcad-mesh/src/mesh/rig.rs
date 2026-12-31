use super::{Mesh, P3, add, dot, length, scale, sub};
use anyhow::{Result, bail};
use std::collections::HashMap;

pub type Quat = [f64; 4];

pub const IDENTITY_QUAT: Quat = [0.0, 0.0, 0.0, 1.0];
pub const MAX_INFLUENCES: usize = 4;
pub const DEFAULT_FPS: f64 = 24.0;

pub type Weights = Vec<Vec<(usize, f64)>>;
pub type Pose = HashMap<usize, Quat>;
pub type Moves = HashMap<usize, P3>;
pub type Scales = HashMap<usize, P3>;
pub type Linear = [[f64; 3]; 3];

pub(crate) const PLAIN: Linear = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Frame {
    pub turn: Quat,
    pub scale: P3,
    pub shape: Linear,
}

impl Default for Frame {
    fn default() -> Frame {
        Frame {
            turn: IDENTITY_QUAT,
            scale: [1.0; 3],
            shape: PLAIN,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Bone {
    pub name: String,
    pub parent: Option<usize>,
    pub head: P3,
    pub tail: P3,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Key {
    pub t: f64,
    pub bone: usize,
    pub rotation: Quat,
}

#[derive(Clone, Debug, PartialEq)]
pub struct MoveKey {
    pub t: f64,
    pub bone: usize,
    pub offset: P3,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ScaleKey {
    pub t: f64,
    pub bone: usize,
    pub scale: P3,
}

#[derive(Clone, Debug, PartialEq)]
pub struct MorphKey {
    pub t: f64,
    pub morph: usize,
    pub weight: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Clip {
    pub name: String,
    pub fps: f64,
    pub keys: Vec<Key>,
    pub moves: Vec<MoveKey>,
    pub scales: Vec<ScaleKey>,
    pub morphs: Vec<MorphKey>,
}

impl Clip {
    pub fn duration(&self) -> f64 {
        self.keys
            .iter()
            .map(|k| k.t)
            .chain(self.moves.iter().map(|k| k.t))
            .chain(self.scales.iter().map(|k| k.t))
            .chain(self.morphs.iter().map(|k| k.t))
            .fold(0.0, f64::max)
    }

    pub fn morph_keys(&self, morph: usize) -> Vec<&MorphKey> {
        let mut keys: Vec<&MorphKey> = self.morphs.iter().filter(|k| k.morph == morph).collect();
        keys.sort_by(|a, b| a.t.total_cmp(&b.t));
        keys
    }

    pub fn bone_scales(&self, bone: usize) -> Vec<&ScaleKey> {
        let mut keys: Vec<&ScaleKey> = self.scales.iter().filter(|k| k.bone == bone).collect();
        keys.sort_by(|a, b| a.t.total_cmp(&b.t));
        keys
    }

    pub fn bone_moves(&self, bone: usize) -> Vec<&MoveKey> {
        let mut keys: Vec<&MoveKey> = self.moves.iter().filter(|k| k.bone == bone).collect();
        keys.sort_by(|a, b| a.t.total_cmp(&b.t));
        keys
    }

    pub fn bone_keys(&self, bone: usize) -> Vec<&Key> {
        let mut keys: Vec<&Key> = self.keys.iter().filter(|k| k.bone == bone).collect();
        keys.sort_by(|a, b| a.t.total_cmp(&b.t));
        keys
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Corrective {
    pub name: String,
    pub bone: usize,
    pub axis: P3,
    pub from: f64,
    pub to: f64,
    pub delta: Vec<P3>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Morph {
    pub name: String,
    pub weight: f64,
    pub delta: Vec<P3>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Rig {
    pub correctives: Vec<Corrective>,
    pub morphs: Vec<Morph>,
    pub bones: Vec<Bone>,
    pub skin: Option<Weights>,
    pub pose: Pose,
    pub moved: Moves,
    pub scaled: Scales,
    pub frames: HashMap<usize, Frame>,
    pub clips: Vec<Clip>,
    pub dq: f64,
    pub twists: Vec<super::skin_twist::Twist>,
}

#[derive(Clone, Copy, Debug)]
pub struct Xf {
    pub r: [[f64; 3]; 3],
    pub t: P3,
}

impl Xf {
    pub fn apply(&self, p: P3) -> P3 {
        add(super::apply(&self.r, p), self.t)
    }

    pub fn then(&self, inner: &Xf) -> Xf {
        Xf {
            r: product(&self.r, &inner.r),
            t: self.apply(inner.t),
        }
    }
}

pub fn quat_mul(a: Quat, b: Quat) -> Quat {
    let [ax, ay, az, aw] = a;
    let [bx, by, bz, bw] = b;
    [
        aw * bx + ax * bw + ay * bz - az * by,
        aw * by - ax * bz + ay * bw + az * bx,
        aw * bz + ax * by - ay * bx + az * bw,
        aw * bw - ax * bx - ay * by - az * bz,
    ]
}

pub fn conjugate(q: Quat) -> Quat {
    [-q[0], -q[1], -q[2], q[3]]
}

pub fn quat_axis_angle(axis: P3, degrees: f64) -> Result<Quat> {
    let n = length(axis);
    if n < 1.0e-12 {
        bail!("the rotation axis must not be zero");
    }
    let half = degrees.to_radians() / 2.0;
    let s = half.sin() / n;
    Ok([axis[0] * s, axis[1] * s, axis[2] * s, half.cos()])
}

pub fn quat_matrix(q: Quat) -> [[f64; 3]; 3] {
    let n = q.iter().map(|v| v * v).sum::<f64>().sqrt();
    let [x, y, z, w] = q.map(|v| v / n);
    [
        [
            1.0 - 2.0 * (y * y + z * z),
            2.0 * (x * y - z * w),
            2.0 * (x * z + y * w),
        ],
        [
            2.0 * (x * y + z * w),
            1.0 - 2.0 * (x * x + z * z),
            2.0 * (y * z - x * w),
        ],
        [
            2.0 * (x * z - y * w),
            2.0 * (y * z + x * w),
            1.0 - 2.0 * (x * x + y * y),
        ],
    ]
}

pub(crate) fn product(a: &Linear, b: &Linear) -> Linear {
    std::array::from_fn(|i| {
        std::array::from_fn(|j| (0..3).map(|k| a[i][k] * b[k][j]).sum())
    })
}

pub(crate) fn transposed(m: &Linear) -> Linear {
    std::array::from_fn(|i| std::array::from_fn(|j| m[j][i]))
}

pub(crate) fn inverse(m: &Linear) -> Linear {
    let [a, b, c] = *m;
    let columns = [super::cross(b, c), super::cross(c, a), super::cross(a, b)];
    let det = dot(a, columns[0]);
    transposed(&columns.map(|column| scale(column, 1.0 / det)))
}

impl Frame {
    pub(crate) fn mirrored(&self, axis: usize) -> Frame {
        let side = |i: usize| if i == axis { -1.0 } else { 1.0 };
        let mut turn = self.turn;
        for (k, v) in turn.iter_mut().take(3).enumerate() {
            *v *= -side(k);
        }
        Frame {
            turn,
            scale: self.scale,
            shape: std::array::from_fn(|i| {
                std::array::from_fn(|j| side(i) * side(j) * self.shape[i][j])
            }),
        }
    }

    fn node(&self) -> Linear {
        product(&self.shape, &quat_matrix(self.turn))
    }
}

pub fn slerp(a: Quat, b: Quat, t: f64) -> Quat {
    let mut cos: f64 = a.iter().zip(&b).map(|(x, y)| x * y).sum();
    let mut b = b;
    if cos < 0.0 {
        cos = -cos;
        b = b.map(|v| -v);
    }
    let (wa, wb) = if cos > 0.9995 {
        (1.0 - t, t)
    } else {
        let angle = cos.acos();
        let s = angle.sin();
        (((1.0 - t) * angle).sin() / s, (t * angle).sin() / s)
    };
    let q: Quat = std::array::from_fn(|k| a[k] * wa + b[k] * wb);
    let n = q.iter().map(|v| v * v).sum::<f64>().sqrt();
    q.map(|v| v / n)
}

pub fn closest_on_segment(p: P3, a: P3, b: P3) -> P3 {
    let ab = sub(b, a);
    let len2 = super::dot(ab, ab);
    let t = if len2 > 1.0e-18 {
        (super::dot(sub(p, a), ab) / len2).clamp(0.0, 1.0)
    } else {
        0.0
    };
    add(a, scale(ab, t))
}

const SOLID_CELLS: f64 = 320.0;
const JITTER: f64 = 0.0137;

struct Solid {
    lo: P3,
    cell: f64,
    dims: [usize; 3],
    inside: Vec<bool>,
}

impl Solid {
    fn of(mesh: &Mesh) -> Solid {
        let (lo, hi) = mesh.bounds().unwrap_or_default();
        let size = (0..3)
            .map(|k| hi[k] - lo[k])
            .fold(0.0, f64::max)
            .max(1.0e-9);
        let cell = size / SOLID_CELLS;
        let lo = sub(lo, [cell; 3]);
        let dims: [usize; 3] =
            std::array::from_fn(|k| ((hi[k] - lo[k]) / cell).ceil() as usize + 2);
        let mut hits: Vec<Vec<f64>> = vec![Vec::new(); dims[0] * dims[1]];
        for t in &mesh.triangles {
            let [a, b, c] = t.map(|i| mesh.positions[i as usize]);
            let x0 = ((a[0].min(b[0]).min(c[0]) - lo[0]) / cell - 0.5)
                .floor()
                .max(0.0) as usize;
            let x1 = ((a[0].max(b[0]).max(c[0]) - lo[0]) / cell - 0.5).ceil() as usize;
            let y0 = ((a[1].min(b[1]).min(c[1]) - lo[1]) / cell - 0.5)
                .floor()
                .max(0.0) as usize;
            let y1 = ((a[1].max(b[1]).max(c[1]) - lo[1]) / cell - 0.5).ceil() as usize;
            for i in x0..=x1.min(dims[0] - 1) {
                for j in y0..=y1.min(dims[1] - 1) {
                    let x = lo[0] + (i as f64 + 0.5 + JITTER) * cell;
                    let y = lo[1] + (j as f64 + 0.5 + JITTER * 0.618) * cell;
                    if let Some(z) = column_hit(a, b, c, x, y) {
                        hits[i * dims[1] + j].push(z);
                    }
                }
            }
        }
        let mut inside = vec![false; dims[0] * dims[1] * dims[2]];
        for (col, zs) in hits.iter_mut().enumerate() {
            zs.sort_by(f64::total_cmp);
            for &[z0, z1] in zs.as_chunks::<2>().0 {
                let k0 = ((z0 - lo[2]) / cell - 0.5).ceil().max(0.0) as usize;
                let k1 = ((z1 - lo[2]) / cell - 0.5).floor();
                if k1 < 0.0 {
                    continue;
                }
                for k in k0..=(k1 as usize).min(dims[2] - 1) {
                    inside[col * dims[2] + k] = true;
                }
            }
        }
        Solid {
            lo,
            cell,
            dims,
            inside,
        }
    }

    fn at(&self, p: P3) -> bool {
        let idx: [isize; 3] =
            std::array::from_fn(|k| ((p[k] - self.lo[k]) / self.cell).floor() as isize);
        if (0..3).any(|k| idx[k] < 0 || idx[k] as usize >= self.dims[k]) {
            return false;
        }
        let [i, j, k] = idx.map(|v| v as usize);
        self.inside[(i * self.dims[1] + j) * self.dims[2] + k]
    }

    fn reaches(&self, from: P3, to: P3) -> bool {
        let steps = (length(sub(to, from)) / (self.cell * 0.5)).ceil().max(1.0) as usize;
        let mut entered = false;
        let mut exit: Option<P3> = None;
        for s in 0..=steps {
            let p = add(from, scale(sub(to, from), s as f64 / steps as f64));
            if self.at(p) {
                if exit.is_some() {
                    return false;
                }
                entered = true;
            } else if entered && exit.is_none() {
                exit = Some(p);
            }
        }
        exit.is_none_or(|e| length(sub(to, e)) <= self.cell * 4.0)
    }
}

fn column_hit(a: P3, b: P3, c: P3, x: f64, y: f64) -> Option<f64> {
    let area = (b[0] - a[0]) * (c[1] - a[1]) - (c[0] - a[0]) * (b[1] - a[1]);
    if area.abs() < 1.0e-12 {
        return None;
    }
    let u = ((b[0] - x) * (c[1] - y) - (c[0] - x) * (b[1] - y)) / area;
    let v = ((c[0] - x) * (a[1] - y) - (a[0] - x) * (c[1] - y)) / area;
    let w = 1.0 - u - v;
    (u >= 0.0 && v >= 0.0 && w >= 0.0).then(|| u * a[2] + v * b[2] + w * c[2])
}

pub fn blend_weights<'a>(
    parts: impl IntoIterator<Item = (&'a [(usize, f64)], f64)>,
) -> Vec<(usize, f64)> {
    let mut sums: Vec<(usize, f64)> = Vec::new();
    for (weights, share) in parts {
        for &(bone, w) in weights {
            match sums.iter_mut().find(|(b, _)| *b == bone) {
                Some((_, sum)) => *sum += w * share,
                None => sums.push((bone, w * share)),
            }
        }
    }
    sums
}

pub fn trim(mut weights: Vec<(usize, f64)>) -> Vec<(usize, f64)> {
    weights.retain(|(_, w)| *w > 0.0);
    weights.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
    weights.truncate(MAX_INFLUENCES);
    let sum: f64 = weights.iter().map(|(_, w)| w).sum();
    weights.iter_mut().for_each(|(_, w)| *w /= sum);
    weights
}

impl Rig {
    pub fn is_empty(&self) -> bool {
        self.bones.is_empty()
    }

    pub fn bone_index(&self, name: &str) -> Option<usize> {
        self.bones.iter().position(|b| b.name == name)
    }

    pub fn bone(&self, name: &str) -> Result<usize> {
        self.bone_index(name).ok_or_else(|| {
            let names: Vec<&str> = self.bones.iter().map(|b| b.name.as_str()).collect();
            anyhow::anyhow!(
                "no bone called `{name}`; the bones are {}",
                if names.is_empty() {
                    "none yet".to_string()
                } else {
                    names.join(", ")
                }
            )
        })
    }

    pub fn children(&self, bone: usize) -> Vec<usize> {
        (0..self.bones.len())
            .filter(|&i| self.bones[i].parent == Some(bone))
            .collect()
    }

    pub fn clip(&self, name: &str) -> Result<usize> {
        self.clips
            .iter()
            .position(|c| c.name == name)
            .ok_or_else(|| {
                let names: Vec<&str> = self.clips.iter().map(|c| c.name.as_str()).collect();
                anyhow::anyhow!(
                    "no clip called `{name}`; the clips are {}",
                    if names.is_empty() {
                        "none yet".to_string()
                    } else {
                        names.join(", ")
                    }
                )
            })
    }

    pub fn skin_fits(&self, mesh: &Mesh) -> bool {
        self.skin
            .as_ref()
            .is_some_and(|s| s.len() == mesh.positions.len())
    }

    pub fn keep(&self, mesh: &Mesh) -> super::decimate::Keep {
        super::decimate::Keep {
            bends: super::skin_cost::Bends::of(self, mesh),
            ..Default::default()
        }
    }

    pub fn is_posed(&self) -> bool {
        self.pose.values().any(|q| *q != IDENTITY_QUAT)
            || self.moved.values().any(|m| *m != [0.0; 3])
            || self.scaled.iter().any(|(b, s)| *s != self.frame(*b).scale)
            || self.morphs.iter().any(|m| m.weight != 0.0)
    }

    pub fn at(&self, clip: usize, t: f64) -> Rig {
        let mut out = self.clone();
        out.pose = self.sample(clip, t);
        out.moved = self.sample_moves(clip, t);
        out.scaled = self.sample_scales(clip, t);
        for (morph, weight) in out.morphs.iter_mut().zip(self.sample_morphs(clip, t)) {
            morph.weight = weight;
        }
        out
    }

    pub fn has_targets(&self) -> bool {
        !self.correctives.is_empty() || !self.morphs.is_empty()
    }

    pub fn targets(&self) -> impl Iterator<Item = (&str, &Vec<P3>)> {
        self.correctives
            .iter()
            .map(|c| (c.name.as_str(), &c.delta))
            .chain(self.morphs.iter().map(|m| (m.name.as_str(), &m.delta)))
    }

    pub fn deltas_mut(&mut self) -> impl Iterator<Item = &mut Vec<P3>> {
        self.correctives
            .iter_mut()
            .map(|c| &mut c.delta)
            .chain(self.morphs.iter_mut().map(|m| &mut m.delta))
    }

    pub fn target_weights(&self, pose: &Pose) -> Vec<f64> {
        let mut out = self.corrective_weights(pose);
        out.extend(self.morphs.iter().map(|m| m.weight));
        out
    }

    pub fn target_track(&self, clip: usize) -> Vec<(f64, Vec<f64>)> {
        let data = &self.clips[clip];
        let mut times: Vec<f64> = data.morphs.iter().map(|k| k.t).collect();
        if !self.correctives.is_empty() {
            let duration = data.duration();
            let frames = (duration * data.fps).ceil() as usize;
            times.extend(
                (0..=frames)
                    .map(|k| k as f64 / data.fps)
                    .filter(|t| *t < duration - 1.0e-9),
            );
            times.push(duration);
            times.extend(data.keys.iter().map(|k| k.t));
        }
        times.sort_by(f64::total_cmp);
        times.dedup_by(|a, b| (*a - *b).abs() < 1.0e-9);
        times
            .into_iter()
            .map(|t| {
                let mut weights = self.corrective_weights(&self.sample(clip, t));
                weights.extend(self.sample_morphs(clip, t));
                (t, weights)
            })
            .collect()
    }

    pub fn rebind(&mut self, from: &Mesh, to: &Mesh) {
        if !self.skin_fits(from) || from.triangles == to.triangles {
            return;
        }
        let surface = super::grid::Surface::new(from);
        let blends: Vec<Vec<(usize, f64)>> =
            super::sdf::collect_indexed(to.positions.len(), |i| {
                let p = to.positions[i];
                if from.positions.get(i) == Some(&p) {
                    return vec![(i, 1.0)];
                }
                let Some(hit) = surface.closest(p) else {
                    return Vec::new();
                };
                let t = from.triangles[hit.triangle as usize];
                let [a, b, c] = from.corners(t);
                let w = super::bake::weights_in(hit.point, a, b, c);
                (0..3).map(|k| (t[k] as usize, w[k])).collect()
            });
        if let Some(skin) = &mut self.skin {
            *skin = blends
                .iter()
                .map(|blend| {
                    trim(blend_weights(
                        blend.iter().map(|&(vertex, share)| (&skin[vertex][..], share)),
                    ))
                })
                .collect();
        }
        for delta in self.deltas_mut() {
            if delta.len() == from.positions.len() {
                *delta = blends
                    .iter()
                    .map(|blend| {
                        blend
                            .iter()
                            .fold([0.0; 3], |sum, &(i, w)| add(sum, scale(delta[i], w)))
                    })
                    .collect();
            }
        }
    }

    pub fn bend_note(&self) -> &'static str {
        if self.skin.is_some() {
            "; the error is measured at rest, so check the bends with `pose`"
        } else {
            ""
        }
    }

    pub fn mirror_skin(&mut self, vertices: usize, axis: usize) {
        let partner: Vec<usize> = self
            .bones
            .iter()
            .enumerate()
            .map(|(i, b)| {
                crate::interp::mirrored_name(&b.name, axis)
                    .and_then(|name| self.bone_index(&name))
                    .unwrap_or(i)
            })
            .collect();
        if let Some(skin) = self.skin.as_mut().filter(|s| s.len() == vertices) {
            let copy: Weights = skin
                .iter()
                .map(|w| w.iter().map(|&(b, w)| (partner[b], w)).collect())
                .collect();
            skin.extend(copy);
        }
        for delta in self.deltas_mut().filter(|d| d.len() == vertices) {
            let copy: Vec<P3> = delta
                .iter()
                .map(|d| {
                    let mut d = *d;
                    d[axis] = -d[axis];
                    d
                })
                .collect();
            delta.extend(copy);
        }
    }

    pub fn transform(&mut self, f: impl Fn(P3) -> P3, turn: Quat) {
        let origin = f([0.0; 3]);
        let linear = |v: P3| sub(f(v), origin);
        let turned = |q: Quat| quat_mul(quat_mul(turn, q), conjugate(turn));
        let spin = quat_matrix(turn);
        for bone in &mut self.bones {
            bone.head = f(bone.head);
            bone.tail = f(bone.tail);
        }
        for delta in self.deltas_mut() {
            delta.iter_mut().for_each(|d| *d = linear(*d));
        }
        for corrective in &mut self.correctives {
            corrective.axis = super::apply(&spin, corrective.axis);
        }
        for twist in &mut self.twists {
            twist.axis = super::apply(&spin, twist.axis);
        }
        let stretched: Vec<usize> = self
            .clips
            .iter()
            .flat_map(|c| c.scales.iter().map(|k| k.bone))
            .chain(self.scaled.keys().copied())
            .collect();
        if turn != IDENTITY_QUAT {
            for bone in stretched {
                self.frames.entry(bone).or_default();
            }
        }
        for frame in self.frames.values_mut() {
            frame.turn = quat_mul(turn, frame.turn);
            frame.shape = product(&product(&spin, &frame.shape), &transposed(&spin));
        }
        self.pose.values_mut().for_each(|q| *q = turned(*q));
        self.moved.values_mut().for_each(|m| *m = linear(*m));
        for clip in &mut self.clips {
            clip.keys
                .iter_mut()
                .for_each(|k| k.rotation = turned(k.rotation));
            clip.moves
                .iter_mut()
                .for_each(|k| k.offset = linear(k.offset));
        }
    }

    pub fn local_offset(&self, bone: usize) -> P3 {
        let b = &self.bones[bone];
        match b.parent {
            Some(p) => sub(b.head, self.bones[p].head),
            None => b.head,
        }
    }

    pub fn posed_offset(&self, bone: usize) -> P3 {
        add(
            self.local_offset(bone),
            self.moved.get(&bone).copied().unwrap_or([0.0; 3]),
        )
    }

    pub fn frame(&self, bone: usize) -> Frame {
        self.frames.get(&bone).copied().unwrap_or_default()
    }

    pub fn posed_scale(&self, bone: usize) -> P3 {
        self.scaled
            .get(&bone)
            .copied()
            .unwrap_or_else(|| self.frame(bone).scale)
    }

    fn parent_frame(&self, bone: usize) -> Frame {
        self.bones[bone]
            .parent
            .map(|p| self.frame(p))
            .unwrap_or_default()
    }

    fn local_matrix(&self, bone: usize, turn: Quat) -> Linear {
        let turn = quat_matrix(turn);
        if self.frames.is_empty() && self.scaled.is_empty() {
            return turn;
        }
        let frame = self.frame(bone);
        let axes = quat_matrix(frame.turn);
        let size = self.posed_scale(bone);
        let sized = axes.map(|row| [0, 1, 2].map(|k| row[k] * size[k]));
        let stretch = product(&product(&sized, &transposed(&axes)), &inverse(&frame.shape));
        product(&product(&self.parent_frame(bone).shape, &turn), &stretch)
    }

    pub fn node_rotation(&self, bone: usize, turn: Quat) -> Quat {
        if self.frames.is_empty() {
            return turn;
        }
        let parent = conjugate(self.parent_frame(bone).turn);
        quat_mul(quat_mul(parent, turn), self.frame(bone).turn)
    }

    pub fn node_offset(&self, bone: usize, offset: P3) -> P3 {
        if self.frames.is_empty() {
            return offset;
        }
        super::apply(&inverse(&self.parent_frame(bone).node()), offset)
    }

    pub fn inverse_bind(&self, bone: usize) -> Xf {
        let head = self.bones[bone].head;
        if self.frames.is_empty() {
            return Xf {
                r: PLAIN,
                t: head.map(|v| -v),
            };
        }
        let r = inverse(&self.frame(bone).node());
        let t = super::apply(&r, head).map(|v| -v);
        Xf { r, t }
    }

    pub fn world(&self, pose: &Pose) -> Vec<Xf> {
        let effective;
        let pose = if self.twists.is_empty() {
            pose
        } else {
            effective = self.effective(pose);
            &effective
        };
        let mut out: Vec<Xf> = Vec::with_capacity(self.bones.len());
        for (i, b) in self.bones.iter().enumerate() {
            let local = Xf {
                r: self.local_matrix(i, pose.get(&i).copied().unwrap_or(IDENTITY_QUAT)),
                t: self.posed_offset(i),
            };
            out.push(match b.parent {
                Some(p) => out[p].then(&local),
                None => local,
            });
        }
        out
    }

    pub fn skin_transforms(&self, pose: &Pose) -> Vec<Xf> {
        self.world(pose)
            .into_iter()
            .zip(&self.bones)
            .map(|(w, b)| Xf {
                r: w.r,
                t: sub(w.t, super::apply(&w.r, b.head)),
            })
            .collect()
    }

    pub fn corrective_weight(&self, corrective: &Corrective, pose: &Pose) -> f64 {
        let q = pose.get(&corrective.bone).copied().unwrap_or(IDENTITY_QUAT);
        let n = length([corrective.axis[0], corrective.axis[1], corrective.axis[2]]);
        let along: f64 = (0..3).map(|k| q[k] * corrective.axis[k] / n).sum();
        let mut angle = (2.0 * along.atan2(q[3])).to_degrees();
        if angle > 180.0 {
            angle -= 360.0;
        } else if angle < -180.0 {
            angle += 360.0;
        }
        let ramp = (angle - corrective.from) / (corrective.to - corrective.from);
        ramp.clamp(0.0, 1.0)
    }

    pub fn corrective_weights(&self, pose: &Pose) -> Vec<f64> {
        self.correctives
            .iter()
            .map(|c| self.corrective_weight(c, pose))
            .collect()
    }

    pub fn corrected(&self, mesh: &Mesh, pose: &Pose) -> Mesh {
        let mut out = mesh.clone();
        for ((_, delta), w) in self.targets().zip(self.target_weights(pose)) {
            if w == 0.0 || delta.len() != out.positions.len() {
                continue;
            }
            for (p, d) in out.positions.iter_mut().zip(delta) {
                *p = add(*p, scale(*d, w));
            }
        }
        out
    }

    pub fn posed(&self, mesh: &Mesh, pose: &Pose) -> Mesh {
        let Some(skin) = self
            .skin
            .as_ref()
            .filter(|s| s.len() == mesh.positions.len())
        else {
            return mesh.clone();
        };
        let xf = self.skin_transforms(pose);
        let mut out = self.corrected(mesh, pose);
        if self.dq > 0.0 {
            out.positions = super::skin_dq::pose_positions(&out.positions, skin, &xf, self.dq);
            return out;
        }
        for (p, weights) in out.positions.iter_mut().zip(skin) {
            let v = *p;
            *p = weights
                .iter()
                .fold([0.0; 3], |sum, (b, w)| add(sum, scale(xf[*b].apply(v), *w)));
        }
        out
    }

    pub fn sample(&self, clip: usize, t: f64) -> Pose {
        let clip = &self.clips[clip];
        let mut pose = Pose::new();
        for bone in 0..self.bones.len() {
            let keys = clip.bone_keys(bone);
            let (Some(first), Some(last)) = (keys.first(), keys.last()) else {
                continue;
            };
            let q = if t <= first.t {
                first.rotation
            } else if t >= last.t {
                last.rotation
            } else {
                let next = keys.iter().position(|k| k.t > t).unwrap_or(keys.len() - 1);
                let (a, b) = (keys[next - 1], keys[next]);
                slerp(a.rotation, b.rotation, (t - a.t) / (b.t - a.t))
            };
            pose.insert(bone, q);
        }
        pose
    }

    pub fn sample_moves(&self, clip: usize, t: f64) -> Moves {
        let clip = &self.clips[clip];
        self.sampled(t, |bone| {
            clip.bone_moves(bone)
                .into_iter()
                .map(|k| (k.t, k.offset))
                .collect()
        })
    }

    pub fn sample_scales(&self, clip: usize, t: f64) -> Scales {
        let clip = &self.clips[clip];
        self.sampled(t, |bone| {
            clip.bone_scales(bone)
                .into_iter()
                .map(|k| (k.t, k.scale))
                .collect()
        })
    }

    fn sampled(&self, t: f64, keys_of: impl Fn(usize) -> Vec<(f64, P3)>) -> HashMap<usize, P3> {
        let mut out = HashMap::new();
        for bone in 0..self.bones.len() {
            let keys = keys_of(bone);
            let (Some(first), Some(last)) = (keys.first(), keys.last()) else {
                continue;
            };
            let value = if t <= first.0 {
                first.1
            } else if t >= last.0 {
                last.1
            } else {
                let next = keys.partition_point(|k| k.0 <= t);
                let (a, b) = (keys[next - 1], keys[next]);
                add(a.1, scale(sub(b.1, a.1), (t - a.0) / (b.0 - a.0)))
            };
            out.insert(bone, value);
        }
        out
    }

    pub fn sample_morphs(&self, clip: usize, t: f64) -> Vec<f64> {
        let clip = &self.clips[clip];
        self.morphs
            .iter()
            .enumerate()
            .map(|(i, morph)| {
                let keys = clip.morph_keys(i);
                let (Some(first), Some(last)) = (keys.first(), keys.last()) else {
                    return morph.weight;
                };
                if t <= first.t {
                    first.weight
                } else if t >= last.t {
                    last.weight
                } else {
                    let next = keys.partition_point(|k| k.t <= t);
                    let (a, b) = (keys[next - 1], keys[next]);
                    a.weight + (b.weight - a.weight) * (t - a.t) / (b.t - a.t)
                }
            })
            .collect()
    }

    pub fn ensure_skin(&mut self, vertices: usize) -> &mut Weights {
        self.skin
            .get_or_insert_with(|| vec![vec![(0, 1.0)]; vertices])
    }

    pub fn bone_distances(&self, mesh: &Mesh) -> Vec<Vec<f64>> {
        let (lo, hi) = mesh.bounds().unwrap_or_default();
        let eps = (length(sub(hi, lo)) * 1.0e-3).max(1.0e-9);
        let solid = Solid::of(mesh);
        let normals = mesh.vertex_normals();
        super::sdf::collect_indexed(mesh.positions.len(), |v| {
            let (p, n) = (mesh.positions[v], normals[v]);
            let start = sub(p, scale(n, solid.cell * 0.75));
            let reach: Vec<(f64, bool)> = self
                .bones
                .iter()
                .map(|b| {
                    let q = closest_on_segment(p, b.head, b.tail);
                    (length(sub(p, q)) + eps, solid.reaches(start, q))
                })
                .collect();
            let any_inside = reach.iter().any(|(_, ok)| *ok);
            reach
                .iter()
                .map(|&(d, ok)| if ok || !any_inside { d } else { f64::INFINITY })
                .collect()
        })
    }

    pub fn auto_skin(&mut self, mesh: &Mesh, power: f64) {
        let weights = self
            .bone_distances(mesh)
            .into_iter()
            .map(|d| {
                let nearest = d.iter().copied().fold(f64::INFINITY, f64::min);
                trim(
                    d.iter()
                        .enumerate()
                        .map(|(i, &d)| (i, (nearest / d).powf(power)))
                        .filter(|(_, w)| *w > 1.0e-4)
                        .collect(),
                )
            })
            .collect();
        self.skin = Some(weights);
    }

    pub fn bind_part(&mut self, mesh: &Mesh, part: u16, bone: usize) -> usize {
        let skin = self.ensure_skin(mesh.positions.len());
        let mut count = 0;
        for (i, w) in skin.iter_mut().enumerate() {
            if mesh.labels.get(i) == Some(&part) {
                *w = vec![(bone, 1.0)];
                count += 1;
            }
        }
        count
    }

    pub fn describe(&self) -> String {
        let n = |v: f64| {
            let s = format!("{v:.3}");
            let s = s.trim_end_matches('0').trim_end_matches('.');
            if s.is_empty() || s == "-0" {
                "0".to_string()
            } else {
                s.to_string()
            }
        };
        let p = |q: P3| format!("{},{},{}", n(q[0]), n(q[1]), n(q[2]));
        let mut out = format!(
            "skeleton of {} bone(s){}\n",
            self.bones.len(),
            if self.skin.is_some() { ", skinned" } else { "" }
        );
        for b in &self.bones {
            let depth = std::iter::successors(b.parent, |&q| self.bones[q].parent).count();
            out.push_str(&format!(
                "{}{} (parent {}) head {} tail {} length {}\n",
                "  ".repeat(depth + 1),
                b.name,
                b.parent.map_or("none", |q| self.bones[q].name.as_str()),
                p(b.head),
                p(b.tail),
                n(length(sub(b.tail, b.head))),
            ));
        }
        for c in &self.correctives {
            out.push_str(&format!(
                "corrective {} on {} axis {} from {} to {} degrees\n",
                c.name,
                self.bones[c.bone].name,
                p(c.axis),
                n(c.from),
                n(c.to)
            ));
        }
        for m in &self.morphs {
            out.push_str(&format!("morph {} at {}\n", m.name, n(m.weight)));
        }
        for c in &self.clips {
            out.push_str(&format!(
                "clip {} at {} fps, {} key(s), {} s\n",
                c.name,
                n(c.fps),
                c.keys.len() + c.moves.len() + c.scales.len() + c.morphs.len(),
                n(c.duration())
            ));
        }
        out
    }
}

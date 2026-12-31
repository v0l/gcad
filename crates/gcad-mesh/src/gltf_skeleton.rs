use crate::gltf::z_up;
use crate::mesh::rig::{
    Bone, Clip, DEFAULT_FPS, IDENTITY_QUAT, Key, MorphKey, MoveKey, Quat, Rig, quat_mul,
};
use crate::mesh::skin_dq::quat_of;
use crate::mesh::{P3, add, cross, dot, length, normalized, scale, sub};
use anyhow::{Result, bail};
use gltf::animation::Interpolation;
use gltf::animation::util::ReadOutputs;
use gltf::buffer::Source;
use std::collections::{HashMap, HashSet};

pub(crate) type Mat = [[f64; 4]; 4];

pub(crate) const IDENTITY: Mat = [
    [1.0, 0.0, 0.0, 0.0],
    [0.0, 1.0, 0.0, 0.0],
    [0.0, 0.0, 1.0, 0.0],
    [0.0, 0.0, 0.0, 1.0],
];

const STILL: f64 = 1.0e-5;
const RIGID: f64 = 1.0e-3;
const STEP_SHARE: f64 = 1.0e-3;

pub(crate) fn columns(m: [[f32; 4]; 4]) -> Mat {
    m.map(|c| c.map(f64::from))
}

pub(crate) fn product(a: &Mat, b: &Mat) -> Mat {
    std::array::from_fn(|c| std::array::from_fn(|r| (0..4).map(|k| a[k][r] * b[c][k]).sum()))
}

pub(crate) fn turned(m: &Mat, v: P3) -> P3 {
    std::array::from_fn(|r| m[0][r] * v[0] + m[1][r] * v[1] + m[2][r] * v[2])
}

pub(crate) fn origin(m: &Mat) -> P3 {
    [m[3][0], m[3][1], m[3][2]]
}

pub(crate) fn moved(m: &Mat, p: P3) -> P3 {
    add(turned(m, p), origin(m))
}

fn axes(m: &Mat) -> [P3; 3] {
    [0, 1, 2].map(|c| [m[c][0], m[c][1], m[c][2]])
}

fn determinant(m: &Mat) -> f64 {
    let [a, b, c] = axes(m);
    dot(a, cross(b, c))
}

pub(crate) fn mirrors(m: &Mat) -> bool {
    determinant(m) < 0.0
}

fn inverse(m: &Mat) -> Option<Mat> {
    let [a, b, c] = axes(m);
    let det = determinant(m);
    if !det.is_normal() {
        return None;
    }
    let rows = [cross(b, c), cross(c, a), cross(a, b)].map(|r| scale(r, 1.0 / det));
    let mut out = IDENTITY;
    for (r, row) in rows.iter().enumerate() {
        for c in 0..3 {
            out[c][r] = row[c];
        }
        out[3][r] = -dot(*row, origin(m));
    }
    Some(out)
}

fn rotation_of(m: &Mat) -> Quat {
    let sign = if mirrors(m) { -1.0 } else { 1.0 };
    let [a, b, _] = axes(m).map(|v| scale(v, sign));
    let x = normalized(a);
    let y = normalized(sub(b, scale(x, dot(x, b))));
    let z = cross(x, y);
    quat_of(&std::array::from_fn(|r| [x[r], y[r], z[r]]))
}

fn uneven(m: &Mat) -> f64 {
    let v = axes(m);
    let size = v.iter().map(|v| length(*v)).fold(0.0, f64::max).max(1.0e-300);
    let mut worst: f64 = 0.0;
    for i in 0..3 {
        for j in i..3 {
            let want = if i == j { 1.0 } else { 0.0 };
            worst = worst.max((dot(v[i], v[j]) / (size * size) - want).abs());
        }
    }
    worst
}

fn turn_size(q: Quat) -> f64 {
    length([q[0], q[1], q[2]])
}

pub(crate) fn unique(name: &str, taken: impl Fn(&str) -> bool) -> String {
    let name = name.split_whitespace().collect::<Vec<_>>().join("_");
    let mut out = name.clone();
    let mut n = 2;
    while taken(&out) {
        out = format!("{name}_{n}");
        n += 1;
    }
    out
}

#[derive(Default)]
pub(crate) struct Tree {
    pub worlds: HashMap<usize, Mat>,
    pub drawn: Vec<usize>,
    order: Vec<usize>,
    parents: HashMap<usize, usize>,
}

impl Tree {
    pub fn of(file: &gltf::Document, scene: &gltf::Scene<'_>) -> Tree {
        let mut tree = Tree::default();
        for node in scene.nodes() {
            tree.walk(node, None);
        }
        tree.drawn = tree.order.clone();
        let children: HashSet<usize> = file
            .nodes()
            .flat_map(|n| n.children().map(|c| c.index()).collect::<Vec<_>>())
            .collect();
        for node in file.nodes().filter(|n| !children.contains(&n.index())) {
            tree.walk(node, None);
        }
        for node in file.nodes() {
            tree.walk(node, None);
        }
        tree
    }

    fn walk(&mut self, node: gltf::Node<'_>, parent: Option<usize>) {
        let index = node.index();
        if self.worlds.contains_key(&index) {
            return;
        }
        let above = parent.map_or(IDENTITY, |p| self.worlds[&p]);
        let world = product(&above, &columns(node.transform().matrix()));
        self.worlds.insert(index, world);
        self.order.push(index);
        if let Some(parent) = parent {
            self.parents.insert(index, parent);
        }
        for child in node.children() {
            self.walk(child, Some(index));
        }
    }

    fn above(&self, node: usize) -> impl Iterator<Item = usize> {
        std::iter::successors(self.parents.get(&node).copied(), |n| {
            self.parents.get(n).copied()
        })
    }
}

struct Joint {
    node: usize,
    into: Mat,
    before: Quat,
    after: Quat,
    head: P3,
    scale: P3,
}

#[derive(Default)]
pub(crate) struct Skeleton {
    pub rig: Rig,
    joints: Vec<Joint>,
    bone_of: HashMap<usize, usize>,
    binds: HashMap<usize, Mat>,
    placements: HashMap<usize, Mat>,
    still: Option<usize>,
    pub uneven: bool,
}

pub(crate) struct Placed {
    pub into: Mat,
    pub bones: Vec<usize>,
}

fn bytes<'a>(blob: &'a [u8]) -> impl Clone + Fn(gltf::Buffer<'a>) -> Option<&'a [u8]> {
    move |buffer| match buffer.source() {
        Source::Bin => Some(blob),
        Source::Uri(_) => None,
    }
}

impl Skeleton {
    pub fn read<'a>(file: &'a gltf::Document, tree: &Tree, blob: &'a [u8]) -> Skeleton {
        let nodes: Vec<_> = file.nodes().collect();
        let drawn = || {
            tree.drawn
                .iter()
                .map(|&i| &nodes[i])
                .filter(|n| n.mesh().is_some())
        };
        let mut out = Skeleton::default();
        let mut joints: HashSet<usize> = HashSet::new();
        let mut carrying: HashSet<usize> = HashSet::new();
        for node in drawn() {
            let held: Vec<usize> = match node.skin() {
                Some(skin) => skin.joints().map(|j| j.index()).collect(),
                None => vec![node.index()],
            };
            if node.skin().is_some() {
                joints.extend(&held);
            }
            for n in held {
                carrying.insert(n);
                carrying.extend(tree.above(n));
            }
        }
        for skin in drawn().filter_map(|n| n.skin()) {
            out.bind(&skin, tree, blob);
        }
        let animated: HashSet<usize> = file
            .animations()
            .flat_map(|a| a.channels().map(|c| c.target()).collect::<Vec<_>>())
            .filter(|t| t.property() != gltf::animation::Property::MorphTargetWeights)
            .map(|t| t.node().index())
            .filter(|n| carrying.contains(n))
            .collect();
        for &n in &tree.order {
            if joints.contains(&n) || animated.contains(&n) {
                out.add(&nodes[n], tree);
            }
        }
        let morphs = drawn()
            .filter_map(|n| n.mesh())
            .flat_map(|m| m.primitives())
            .any(|p| p.morph_targets().next().is_some());
        let loose = drawn().any(|n| n.skin().is_none() && out.holder(n.index(), tree).is_none());
        if loose && (morphs || !out.joints.is_empty()) {
            out.still = Some(out.rig.bones.len());
            let name = unique("root", |n| out.rig.bone_index(n).is_some());
            out.rig.bones.push(Bone {
                name,
                parent: None,
                head: [0.0; 3],
                tail: [0.0; 3],
            });
        }
        out.tails(tree);
        out.pose(&nodes);
        out
    }

    fn bind(&mut self, skin: &gltf::Skin<'_>, tree: &Tree, blob: &[u8]) {
        if self.placements.contains_key(&skin.index()) {
            return;
        }
        let joints: Vec<usize> = skin.joints().map(|j| j.index()).collect();
        let mut inverses: Vec<Mat> = skin
            .reader(|b| match b.source() {
                Source::Bin => Some(blob),
                Source::Uri(_) => None,
            })
            .read_inverse_bind_matrices()
            .map(|m| m.map(columns).collect())
            .unwrap_or_default();
        inverses.resize(joints.len(), IDENTITY);
        let known = joints
            .iter()
            .position(|j| self.binds.contains_key(j))
            .unwrap_or(0);
        let Some(first) = joints.get(known) else {
            return;
        };
        let anchor = self.binds.get(first).unwrap_or(&tree.worlds[first]);
        let into = product(anchor, &inverses[known]);
        for (joint, ibm) in joints.iter().zip(&inverses) {
            let bind = inverse(ibm).map_or(tree.worlds[joint], |m| product(&into, &m));
            self.binds.entry(*joint).or_insert(bind);
        }
        self.placements.insert(skin.index(), into);
    }

    fn add(&mut self, node: &gltf::Node<'_>, tree: &Tree) {
        let index = node.index();
        let world = tree.worlds[&index];
        let bind = *self.binds.entry(index).or_insert(world);
        let parent = tree.above(index).find(|n| self.bone_of.contains_key(n));
        let above = tree
            .above(index)
            .next()
            .map_or(IDENTITY, |p| tree.worlds[&p]);
        let into = match parent {
            Some(p) if self.binds[&p] != tree.worlds[&p] => inverse(&tree.worlds[&p])
                .map_or(above, |back| {
                    product(&self.binds[&p], &product(&back, &above))
                }),
            _ => above,
        };
        let (_, rest, size) = node.transform().decomposed();
        let size = size.map(f64::from);
        let mut sized = inverse(&bind).unwrap_or(IDENTITY);
        for column in &mut sized {
            for k in 0..3 {
                column[k] *= size[k];
            }
        }
        let turn = crate::mesh::rig::quat_matrix(rest.map(f64::from));
        let mut local = IDENTITY;
        for c in 0..3 {
            for r in 0..3 {
                local[c][r] = turn[r][c];
            }
        }
        let whole = product(&into, &product(&local, &sized));
        self.uneven |= uneven(&whole) > RIGID
            || uneven(&into) > RIGID
            || (determinant(&whole) - 1.0).abs() > RIGID;
        let head = origin(&bind);
        let name = node.name().unwrap_or("joint");
        let name = unique(name, |n| self.rig.bone_index(n).is_some());
        self.bone_of.insert(index, self.rig.bones.len());
        self.rig.bones.push(Bone {
            name,
            parent: parent.map(|p| self.bone_of[&p]),
            head: z_up(head),
            tail: z_up(head),
        });
        self.joints.push(Joint {
            node: index,
            before: rotation_of(&into),
            after: rotation_of(&sized),
            into,
            head,
            scale: size,
        });
    }

    fn tails(&mut self, tree: &Tree) {
        let mut size = tree
            .drawn
            .iter()
            .map(|n| length(origin(&tree.worlds[n])))
            .fold(0.0, f64::max);
        for bone in &self.rig.bones {
            size = size.max(length(bone.head));
        }
        let stub = if size > 0.0 { size * 0.1 } else { 1.0 };
        for i in 0..self.rig.bones.len() {
            let head = self.rig.bones[i].head;
            let children = self.rig.children(i);
            let mut along = [0.0; 3];
            for &c in &children {
                let d = sub(self.rig.bones[c].head, head);
                along = add(along, scale(d, 1.0 / children.len() as f64));
            }
            if length(along) <= stub * STILL
                && let Some(p) = self.rig.bones[i].parent
            {
                along = sub(self.rig.bones[p].tail, self.rig.bones[p].head);
            }
            if length(along) <= stub * STILL {
                along = [0.0, 0.0, stub];
            }
            self.rig.bones[i].tail = add(head, along);
        }
    }

    fn reach(&self) -> f64 {
        self.joints
            .iter()
            .map(|j| length(j.head))
            .fold(0.0, f64::max)
            .max(1.0e-9)
    }

    fn pose(&mut self, nodes: &[gltf::Node<'_>]) {
        let near = self.reach() * STILL;
        for (bone, joint) in self.joints.iter().enumerate() {
            let (at, turn, _) = nodes[joint.node].transform().decomposed();
            let turn = joint.turn(turn.map(f64::from));
            let offset = joint.offset(at.map(f64::from));
            if turn_size(turn) > STILL {
                self.rig.pose.insert(bone, turn);
            }
            if length(offset) > near {
                self.rig.moved.insert(bone, offset);
            }
        }
    }

    fn holder(&self, node: usize, tree: &Tree) -> Option<usize> {
        std::iter::once(node)
            .chain(tree.above(node))
            .find(|n| self.bone_of.contains_key(n))
    }

    pub fn place(&self, node: &gltf::Node<'_>, tree: &Tree) -> Placed {
        if let Some(skin) = node.skin()
            && let Some(into) = self.placements.get(&skin.index())
        {
            return Placed {
                into: *into,
                bones: skin.joints().map(|j| self.bone_of[&j.index()]).collect(),
            };
        }
        let world = tree.worlds[&node.index()];
        match self.holder(node.index(), tree) {
            Some(n) => {
                let (bind, rest) = (self.binds[&n], tree.worlds[&n]);
                let into = match inverse(&rest).filter(|_| bind != rest) {
                    Some(back) => product(&bind, &product(&back, &world)),
                    None => world,
                };
                Placed {
                    into,
                    bones: vec![self.bone_of[&n]],
                }
            }
            None => Placed {
                into: world,
                bones: self.still.into_iter().collect(),
            },
        }
    }

    pub fn clips(
        &mut self,
        file: &gltf::Document,
        blob: &[u8],
        morphs: &HashMap<(usize, usize), usize>,
    ) -> Result<Vec<&'static str>> {
        let mut unread = Vec::new();
        for (n, animation) in file.animations().enumerate() {
            let name = animation
                .name()
                .map_or_else(|| format!("clip_{}", n + 1), str::to_string);
            let name = unique(&name, |n| self.rig.clips.iter().any(|c| c.name == n));
            let channels: Vec<_> = animation.channels().collect();
            let inputs: Vec<Option<Vec<f64>>> = channels
                .iter()
                .map(|c| {
                    c.reader(bytes(blob))
                        .read_inputs()
                        .map(|t| t.map(f64::from).collect())
                })
                .collect();
            let fps = rate(inputs.iter().flatten());
            let mut clip = Clip {
                name,
                fps,
                keys: Vec::new(),
                moves: Vec::new(),
                morphs: Vec::new(),
            };
            for (channel, times) in channels.iter().zip(&inputs) {
                let node = channel.target().node().index();
                let outputs = channel.reader(bytes(blob)).read_outputs();
                let (Some(times), Some(outputs)) = (times, outputs) else {
                    unread.push("clips");
                    continue;
                };
                let way = channel.sampler().interpolation();
                let bone = self.bone_of.get(&node).copied();
                match (outputs, bone) {
                    (ReadOutputs::Rotations(turns), Some(bone)) => {
                        let values = turns.into_f32().map(|q| q.map(f64::from)).collect();
                        let joint = &self.joints[bone];
                        for (t, q) in keyed(times, values, way, fps)? {
                            let rotation = joint.turn(q);
                            clip.keys.push(Key { t, bone, rotation });
                        }
                    }
                    (ReadOutputs::Translations(steps), Some(bone)) => {
                        let values = steps.map(|p| p.map(f64::from)).collect();
                        let joint = &self.joints[bone];
                        for (t, p) in keyed(times, values, way, fps)? {
                            let offset = joint.offset(p);
                            clip.moves.push(MoveKey { t, bone, offset });
                        }
                    }
                    (ReadOutputs::Scales(sizes), Some(bone)) => {
                        let values = sizes.map(|p| p.map(f64::from)).collect();
                        let rest = self.joints[bone].scale;
                        let still = keyed(times, values, way, fps)?
                            .iter()
                            .all(|(_, s)| length(sub(*s, rest)) <= length(rest) * RIGID);
                        if !still {
                            unread.push("scale keys");
                        }
                    }
                    (ReadOutputs::MorphTargetWeights(weights), _) => {
                        let flat: Vec<f64> = weights.into_f32().map(f64::from).collect();
                        let count = (0..).take_while(|i| morphs.contains_key(&(node, *i))).count();
                        for i in 0..count {
                            let values = flat.iter().skip(i).step_by(count).map(|w| [*w]);
                            for (t, [weight]) in keyed(times, values.collect(), way, fps)? {
                                let morph = morphs[&(node, i)];
                                clip.morphs.push(MorphKey { t, morph, weight });
                            }
                        }
                    }
                    _ => {}
                }
            }
            for (&bone, &rotation) in &self.rig.pose {
                if !clip.keys.iter().any(|k| k.bone == bone) {
                    clip.keys.push(Key {
                        t: 0.0,
                        bone,
                        rotation,
                    });
                }
            }
            for (&bone, &offset) in &self.rig.moved {
                if !clip.moves.iter().any(|k| k.bone == bone) {
                    clip.moves.push(MoveKey {
                        t: 0.0,
                        bone,
                        offset,
                    });
                }
            }
            clip.keys
                .sort_by(|a, b| (a.bone, a.t).partial_cmp(&(b.bone, b.t)).expect("finite"));
            clip.moves
                .sort_by(|a, b| (a.bone, a.t).partial_cmp(&(b.bone, b.t)).expect("finite"));
            if !clip.keys.is_empty() || !clip.moves.is_empty() || !clip.morphs.is_empty() {
                self.rig.clips.push(clip);
            }
        }
        Ok(unread)
    }
}

impl Joint {
    fn turn(&self, q: Quat) -> Quat {
        let q = quat_mul(quat_mul(self.before, q), self.after);
        let n = q.iter().map(|v| v * v).sum::<f64>().sqrt();
        if n < 1.0e-12 {
            return IDENTITY_QUAT;
        }
        let v = z_up([q[0], q[1], q[2]]);
        [v[0], v[1], v[2], q[3]].map(|v| v / n)
    }

    fn offset(&self, at: P3) -> P3 {
        z_up(sub(moved(&self.into, at), self.head))
    }
}

fn rate<'a>(inputs: impl Iterator<Item = &'a Vec<f64>>) -> f64 {
    let mut gaps: Vec<f64> = inputs
        .flat_map(|times| times.windows(2).map(|w| w[1] - w[0]))
        .filter(|gap| *gap > 0.0)
        .collect();
    gaps.sort_by(f64::total_cmp);
    gaps.get(gaps.len() / 2)
        .map_or(DEFAULT_FPS, |gap| (1.0 / gap).round().max(DEFAULT_FPS))
}

fn keyed<const N: usize>(
    times: &[f64],
    values: Vec<[f64; N]>,
    way: Interpolation,
    fps: f64,
) -> Result<Vec<(f64, [f64; N])>> {
    let each = if way == Interpolation::CubicSpline { 3 } else { 1 };
    if values.len() < times.len() * each {
        bail!("an animation has fewer values than times");
    }
    if times.iter().any(|t| !t.is_finite()) || values.iter().flatten().any(|v| !v.is_finite()) {
        bail!("an animation has a key that is not a number");
    }
    let mut out = Vec::new();
    for (k, &t) in times.iter().enumerate() {
        let next = times.get(k + 1).copied().filter(|n| *n > t);
        match way {
            Interpolation::Linear => out.push((t, values[k])),
            Interpolation::Step => {
                out.push((t, values[k]));
                if let Some(next) = next {
                    out.push((next - (next - t) * STEP_SHARE, values[k]));
                }
            }
            Interpolation::CubicSpline => {
                let from = values[k * 3 + 1];
                out.push((t, from));
                let Some(next) = next else {
                    continue;
                };
                let gap = next - t;
                let (leave, arrive, to) =
                    (values[k * 3 + 2], values[k * 3 + 3], values[k * 3 + 4]);
                let steps = (gap * fps).ceil() as usize;
                for step in 1..steps {
                    let s = step as f64 / steps as f64;
                    let (s2, s3) = (s * s, s * s * s);
                    let mixed = std::array::from_fn(|i| {
                        (2.0 * s3 - 3.0 * s2 + 1.0) * from[i]
                            + (s3 - 2.0 * s2 + s) * gap * leave[i]
                            + (3.0 * s2 - 2.0 * s3) * to[i]
                            + (s3 - s2) * gap * arrive[i]
                    });
                    out.push((t + gap * s, mixed));
                }
            }
        }
    }
    Ok(out)
}

use gcad_mesh::glb::Buffer;
use gcad_mesh::gltf_read::{Imported, read_glb};
use gcad_mesh::mesh::rig::quat_matrix;
use gcad_mesh::mesh::texture::Alpha;
use gcad_mesh::{Body, Model, RawBody};
use gltf::animation::Interpolation;
use gltf::animation::util::ReadOutputs;
use serde_json::json;
use std::collections::HashMap;
use std::sync::Arc;

type P3 = [f64; 3];
type Q = [f64; 4];
type Mat = [[f64; 4]; 4];
type Corner = (P3, [f64; 2]);

const PNG: &[u8] = b"not decoded, only carried";

fn product(a: &Mat, b: &Mat) -> Mat {
    std::array::from_fn(|c| std::array::from_fn(|r| (0..4).map(|k| a[k][r] * b[c][k]).sum()))
}

fn apply(m: &Mat, p: P3) -> P3 {
    std::array::from_fn(|r| m[0][r] * p[0] + m[1][r] * p[1] + m[2][r] * p[2] + m[3][r])
}

fn shift(t: P3) -> Mat {
    let mut m = trs([0.0; 3], [0.0, 0.0, 0.0, 1.0], [1.0; 3]);
    m[3] = [t[0], t[1], t[2], 1.0];
    m
}

fn trs(t: P3, q: Q, s: P3) -> Mat {
    let r = quat_matrix(q);
    let column = |c: usize| [r[0][c] * s[c], r[1][c] * s[c], r[2][c] * s[c], 0.0];
    [column(0), column(1), column(2), [t[0], t[1], t[2], 1.0]]
}

fn undo(t: P3, q: Q, s: P3) -> Mat {
    let grow = trs([0.0; 3], [0.0, 0.0, 0.0, 1.0], s.map(|v| 1.0 / v));
    let turn = trs([0.0; 3], [-q[0], -q[1], -q[2], q[3]], [1.0; 3]);
    product(&grow, &product(&turn, &shift(t.map(|v| -v))))
}

fn turn(axis: usize, degrees: f64) -> Q {
    let (s, c) = (degrees.to_radians() / 2.0).sin_cos();
    let mut q = [0.0, 0.0, 0.0, c];
    q[axis] = s;
    q
}

fn value<const N: usize>(times: &[f64], values: &[[f64; N]], way: Interpolation, t: f64) -> [f64; N] {
    let cubic = way == Interpolation::CubicSpline;
    let at = |k: usize| if cubic { values[k * 3 + 1] } else { values[k] };
    let last = times.len() - 1;
    if t <= times[0] {
        return at(0);
    }
    if t >= times[last] {
        return at(last);
    }
    let k = times.iter().rposition(|x| *x <= t).unwrap();
    let gap = times[k + 1] - times[k];
    let s = (t - times[k]) / gap;
    match way {
        Interpolation::Step => at(k),
        Interpolation::CubicSpline => {
            let (s2, s3) = (s * s, s * s * s);
            std::array::from_fn(|i| {
                (2.0 * s3 - 3.0 * s2 + 1.0) * at(k)[i]
                    + (s3 - 2.0 * s2 + s) * gap * values[k * 3 + 2][i]
                    + (3.0 * s2 - 2.0 * s3) * at(k + 1)[i]
                    + (s3 - s2) * gap * values[k * 3 + 3][i]
            })
        }
        Interpolation::Linear => {
            let (a, mut b) = (at(k), at(k + 1));
            if N == 4 {
                let cos: f64 = (0..N).map(|i| a[i] * b[i]).sum();
                if cos < 0.0 {
                    b = b.map(|v| -v);
                }
                let angle = cos.abs().min(1.0).acos();
                if angle > 1.0e-4 {
                    return std::array::from_fn(|i| {
                        (((1.0 - s) * angle).sin() * a[i] + (s * angle).sin() * b[i]) / angle.sin()
                    });
                }
            }
            std::array::from_fn(|i| a[i] + (b[i] - a[i]) * s)
        }
    }
}

fn played(bytes: &[u8], clip: Option<usize>, t: f64) -> Vec<[Corner; 3]> {
    let file = gltf::Gltf::from_slice(bytes).unwrap();
    let blob = file.blob.as_deref().unwrap();
    let data = |_: gltf::Buffer<'_>| Some(blob);
    let mut local: Vec<(P3, Q, P3)> = file
        .nodes()
        .map(|n| {
            let (t, q, s) = n.transform().decomposed();
            (t.map(f64::from), q.map(f64::from), s.map(f64::from))
        })
        .collect();
    let mirrored: Vec<bool> = local.iter().map(|(_, _, s)| s.iter().product::<f64>() < 0.0).collect();
    let mut weights: HashMap<usize, Vec<f64>> = HashMap::new();
    for node in file.nodes() {
        if let Some(mesh) = node.mesh() {
            let own = node.weights().or(mesh.weights()).unwrap_or_default();
            weights.insert(node.index(), own.iter().map(|w| f64::from(*w)).collect());
        }
    }
    for channel in clip.into_iter().flat_map(|c| file.animations().nth(c).unwrap().channels().collect::<Vec<_>>()) {
        let node = channel.target().node().index();
        let way = channel.sampler().interpolation();
        let reader = channel.reader(data);
        let times: Vec<f64> = reader.read_inputs().unwrap().map(f64::from).collect();
        match reader.read_outputs().unwrap() {
            ReadOutputs::Translations(v) => {
                let v: Vec<_> = v.map(|v| v.map(f64::from)).collect();
                local[node].0 = value(&times, &v, way, t);
            }
            ReadOutputs::Rotations(v) => {
                let v: Vec<_> = v.into_f32().map(|v| v.map(f64::from)).collect();
                local[node].1 = value(&times, &v, way, t);
            }
            ReadOutputs::Scales(v) => {
                let v: Vec<_> = v.map(|v| v.map(f64::from)).collect();
                local[node].2 = value(&times, &v, way, t);
            }
            ReadOutputs::MorphTargetWeights(v) => {
                let v: Vec<f64> = v.into_f32().map(f64::from).collect();
                let each = if way == Interpolation::CubicSpline { 3 } else { 1 };
                let count = v.len() / times.len() / each;
                let own = (0..count)
                    .map(|i| {
                        let v: Vec<[f64; 1]> = v.iter().skip(i).step_by(count).map(|w| [*w]).collect();
                        value(&times, &v, way, t)[0]
                    })
                    .collect();
                weights.insert(node, own);
            }
        }
    }
    let parents: HashMap<usize, usize> = file
        .nodes()
        .flat_map(|n| n.children().map(|c| (c.index(), n.index())).collect::<Vec<_>>())
        .collect();
    let world = |node: usize| {
        let of = |n: usize| trs(local[n].0, local[n].1, local[n].2);
        let mut m = of(node);
        let mut at = node;
        while let Some(&p) = parents.get(&at) {
            m = product(&of(p), &m);
            at = p;
        }
        m
    };
    let mut order = Vec::new();
    let scene = file.default_scene().or(file.scenes().next()).unwrap();
    let mut stack: Vec<_> = scene.nodes().collect();
    stack.reverse();
    while let Some(node) = stack.pop() {
        let mut children: Vec<_> = node.children().collect();
        children.reverse();
        stack.extend(children);
        order.push(node);
    }
    let mut out = Vec::new();
    for node in order {
        let Some(mesh) = node.mesh() else { continue };
        let own = world(node.index());
        let chain = std::iter::successors(Some(node.index()), |n| parents.get(n).copied());
        let flipped = node.skin().is_none() && chain.filter(|n| mirrored[*n]).count() % 2 == 1;
        let joints: Option<Vec<Mat>> = node.skin().map(|skin| {
            let inverses: Vec<Mat> = skin
                .reader(data)
                .read_inverse_bind_matrices()
                .map(|all| all.map(|m| m.map(|c| c.map(f64::from))).collect())
                .unwrap_or_else(|| vec![shift([0.0; 3]); skin.joints().count()]);
            skin.joints()
                .zip(&inverses)
                .map(|(j, m)| product(&world(j.index()), m))
                .collect()
        });
        for primitive in mesh.primitives() {
            let reader = primitive.reader(data);
            let mut points: Vec<P3> =
                reader.read_positions().unwrap().map(|p| p.map(f64::from)).collect();
            let rest = points.clone();
            for ((deltas, _, _), w) in reader.read_morph_targets().zip(&weights[&node.index()]) {
                for (p, d) in points.iter_mut().zip(deltas.into_iter().flatten()) {
                    *p = std::array::from_fn(|k| p[k] + f64::from(d[k]) * w);
                }
            }
            if let Some(joints) = &joints {
                let j: Vec<[u16; 4]> = reader.read_joints(0).unwrap().into_u16().collect();
                let w: Vec<[f32; 4]> = reader.read_weights(0).unwrap().into_f32().collect();
                for (i, p) in points.iter_mut().enumerate() {
                    let total: f64 = w[i].iter().map(|w| f64::from(*w)).sum();
                    let mut sum = [0.0; 3];
                    for k in 0..4 {
                        let q = apply(&joints[j[i][k] as usize], *p);
                        for axis in 0..3 {
                            sum[axis] += q[axis] * f64::from(w[i][k]) / total;
                        }
                    }
                    *p = sum;
                }
            } else {
                points.iter_mut().for_each(|p| *p = apply(&own, *p));
            }
            let set = primitive
                .material()
                .pbr_metallic_roughness()
                .base_color_texture()
                .map_or(0, |t| t.tex_coord());
            let uvs: Vec<[f64; 2]> = match reader.read_tex_coords(set) {
                Some(uv) => uv.into_f32().map(|uv| uv.map(f64::from)).collect(),
                None => vec![[0.0; 2]; points.len()],
            };
            let indices: Vec<u32> = match reader.read_indices() {
                Some(i) => i.into_u32().collect(),
                None => (0..points.len() as u32).collect(),
            };
            for &[a, b, c] in indices.as_chunks::<3>().0 {
                let t = if flipped { [a, c, b] } else { [a, b, c] };
                let [a, b, c] = t.map(|i| rest[i as usize]);
                if a != b && b != c && c != a {
                    out.push(t.map(|i| {
                        let [x, y, z] = points[i as usize];
                        ([x, -z, y], uvs[i as usize])
                    }));
                }
            }
        }
    }
    out
}

fn posed(file: &Imported, clip: Option<usize>, t: f64) -> Vec<[Corner; 3]> {
    let rig = match clip {
        Some(clip) => file.rig.at(clip, t),
        None => file.rig.clone(),
    };
    let mesh = rig.posed(&file.mesh, &rig.pose);
    (0..mesh.triangles.len())
        .map(|f| {
            let p = mesh.corners(mesh.triangles[f]);
            let uv = mesh.uvs.get(f).copied().unwrap_or_default();
            [0, 1, 2].map(|k| (p[k], uv[k]))
        })
        .collect()
}

fn gap(a: &[Corner; 3], b: &[Corner; 3]) -> (f64, f64) {
    let far = |a: &[f64], b: &[f64]| {
        let sum: f64 = a.iter().zip(b).map(|(a, b)| (a - b) * (a - b)).sum();
        sum.sqrt()
    };
    (0..3)
        .map(|turn| {
            let pairs = (0..3).map(|k| (&a[k], &b[(k + turn) % 3]));
            pairs.fold((0.0f64, 0.0f64), |(p, uv), (a, b)| {
                (p.max(far(&a.0, &b.0)), uv.max(far(&a.1, &b.1)))
            })
        })
        .min_by(|a, b| (a.0 + a.1).total_cmp(&(b.0 + b.1)))
        .unwrap()
}

fn worst(want: &[[Corner; 3]], got: &[[Corner; 3]]) -> (f64, f64) {
    assert_eq!(want.len(), got.len(), "triangle count");
    let mut size: f64 = 0.0;
    for (p, _) in want.iter().flatten() {
        size = size.max(p.iter().map(|v| v.abs()).fold(0.0, f64::max));
    }
    let (p, uv) = want
        .iter()
        .zip(got)
        .map(|(a, b)| gap(a, b))
        .fold((0.0f64, 0.0f64), |a, b| (a.0.max(b.0), a.1.max(b.1)));
    (p / size, uv)
}

fn moments(file: &Imported) -> Vec<(Option<usize>, f64)> {
    let mut out = vec![(None, 0.0)];
    for (c, clip) in file.rig.clips.iter().enumerate() {
        out.extend((0..=16).map(|k| (Some(c), clip.duration() * f64::from(k) / 16.0)));
    }
    out
}

fn exported(file: &Imported) -> Vec<u8> {
    let parts = file.mesh.parts.len();
    let body = Body::new(
        RawBody {
            name: "body".into(),
            mesh: Arc::new(file.mesh.clone()),
            rig: Some(file.rig.clone()).filter(|r| !r.is_empty()),
            tints: vec![[1.0; 3]; parts],
            gloss: vec![Default::default(); parts],
            colours: Vec::new(),
            detail: None,
        },
        true,
    );
    Model {
        bodies: vec![body],
        ..Default::default()
    }
    .to_glb()
    .unwrap()
}

fn check(bytes: &[u8], tolerance: f64) -> Imported {
    let file = read_glb(bytes).unwrap();
    let back = read_glb(&exported(&file)).unwrap();
    for (clip, t) in moments(&file) {
        let want = played(bytes, clip, t);
        let got = posed(&file, clip, t);
        let (p, uv) = worst(&want, &got);
        assert!(p < tolerance && uv < 1.0e-5, "clip {clip:?} at {t}: {p} {uv}");
        let (p, uv) = worst(&got, &posed(&back, clip, t));
        assert!(p < tolerance && uv < 1.0e-5, "exported clip {clip:?} at {t}: {p} {uv}");
    }
    file
}

fn floats(b: &mut Buffer, values: &[f64], width: usize) -> usize {
    let kind = ["SCALAR", "VEC2", "VEC3", "VEC4"][width - 1];
    let values: Vec<f32> = values.iter().map(|v| *v as f32).collect();
    b.floats(&values, width, kind, None, true)
}

fn arm() -> Vec<u8> {
    arm_with(|_, _| {})
}

fn arm_with(edit: impl Fn(&mut Buffer, &mut serde_json::Value)) -> Vec<u8> {
    let mut b = Buffer::default();
    let armature = ([0.2, 0.0, 0.1], turn(0, -90.0), [0.01; 3]);
    let upper = ([0.0, 0.0, 10.0], turn(2, 30.0), [1.0; 3]);
    let lower = ([0.0, 0.0, 100.0], turn(0, 20.0), [1.0; 3]);
    let undone = |chain: &[(P3, Q, P3)]| {
        chain.iter().fold(trs([0.0; 3], [0.0, 0.0, 0.0, 1.0], [1.0; 3]), |m, (t, q, s)| {
            product(&undo(*t, *q, *s), &m)
        })
    };
    let binds: Vec<f32> = [undone(&[armature, upper]), undone(&[armature, upper, lower])]
        .iter()
        .flatten()
        .flatten()
        .map(|v| *v as f32)
        .collect();
    let ibm = b.floats(&binds, 16, "MAT4", None, false);

    let (mut points, mut uvs, mut weights, mut joints) = (vec![], vec![], vec![], vec![]);
    let (mut wide, mut tall) = (vec![], vec![]);
    let mut faces: Vec<u32> = Vec::new();
    for side in 0..4 {
        for row in 0..=8 {
            for edge in 0..2 {
                let angle = f64::from(side + edge) * std::f64::consts::FRAC_PI_2;
                let y = f64::from(row) * 0.25;
                points.extend([0.2 + angle.cos() * 0.2, y, 0.1 + angle.sin() * 0.2]);
                uvs.extend([f64::from(side + edge) * 0.5, y]);
                let w = (y / 2.0).clamp(0.0, 1.0);
                weights.extend([1.0 - w, w, 0.0, 0.0]);
                joints.extend([0u16, 1, 0, 0]);
                wide.extend([angle.cos() * 0.1, 0.0, angle.sin() * 0.1]);
                tall.extend([0.0, y * 0.2, 0.0]);
            }
            if row < 8 {
                let at = side as u32 * 18 + row as u32 * 2;
                faces.extend([at, at + 2, at + 1, at + 1, at + 2, at + 3]);
            }
        }
    }
    let position = floats(&mut b, &points, 3);
    let uv = floats(&mut b, &uvs, 2);
    let weight = floats(&mut b, &weights, 4);
    let bytes: Vec<u8> = joints.iter().flat_map(|j| j.to_le_bytes()).collect();
    let joint = b.accessor(&bytes, None, 5123, joints.len() / 4, "VEC4", None);
    let targets = [floats(&mut b, &wide, 3), floats(&mut b, &tall, 3)];
    let index = b.indices(&faces);
    let blade = floats(&mut b, &[0.0, 0.0, 0.0, 30.0, 0.0, 0.0, 0.0, 0.0, 60.0], 3);
    let blade_uv = floats(&mut b, &[0.0, 0.0, 1.0, 0.0, 0.0, 1.0], 2);

    let beats = floats(&mut b, &[0.0, 0.5, 1.25], 1);
    let bends: Vec<f64> = [0.0, 70.0, -40.0].iter().flat_map(|d| turn(0, *d)).collect();
    let bends = floats(&mut b, &bends, 4);
    let steps: Vec<f64> = [30.0, 60.0, 10.0].iter().flat_map(|d| turn(2, *d)).collect();
    let steps = floats(&mut b, &steps, 4);
    let mut slides = Vec::new();
    for (z, slope) in [(100.0, 40.0), (130.0, 0.0), (90.0, -60.0)] {
        slides.extend([0.0, 0.0, slope, 0.0, 0.0, z, 0.0, 0.0, slope]);
    }
    let slides = floats(&mut b, &slides, 3);
    let swells = floats(&mut b, &[0.0, 0.0, 1.0, 0.25, 0.5, 1.0], 1);
    let picture = b.view(PNG, None);

    let mut doc = json!({
        "asset": {"version": "2.0"},
        "scene": 0,
        "scenes": [{"nodes": [0, 4, 5]}],
        "nodes": [
            {"name": "armature", "translation": armature.0, "rotation": armature.1, "scale": armature.2, "children": [1]},
            {"name": "upper", "translation": upper.0, "rotation": upper.1, "children": [2]},
            {"name": "lower", "translation": lower.0, "rotation": turn(0, 45.0), "children": [3]},
            {"name": "blade", "translation": [0.0, 5.0, 100.0], "mesh": 1},
            {"name": "arm", "translation": [9.0, 9.0, 9.0], "mesh": 0, "skin": 0, "weights": [0.5, 0.0]},
            {"name": "stand", "translation": [1.0, 0.0, 0.0], "scale": [0.01, 0.01, 0.01], "mesh": 1},
        ],
        "skins": [{"joints": [1, 2], "inverseBindMatrices": ibm}],
        "meshes": [
            {
                "primitives": [{
                    "attributes": {"POSITION": position, "TEXCOORD_0": uv, "WEIGHTS_0": weight, "JOINTS_0": joint},
                    "targets": [{"POSITION": targets[0]}, {"POSITION": targets[1]}],
                    "indices": index,
                    "material": 0,
                }],
                "extras": {"targetNames": ["wide", "tall"]},
            },
            {"primitives": [{"attributes": {"POSITION": blade, "TEXCOORD_0": blade_uv}, "material": 1}]},
        ],
        "materials": [
            {"name": "skin", "alphaMode": "MASK", "alphaCutoff": 0.25, "doubleSided": true,
             "pbrMetallicRoughness": {"baseColorTexture": {"index": 0}}},
            {"name": "steel", "pbrMetallicRoughness": {"baseColorTexture": {"index": 0}}},
        ],
        "textures": [{"source": 0, "sampler": 0}],
        "samplers": [{"magFilter": 9728, "wrapS": 10497, "wrapT": 33648}],
        "images": [{"name": "paint", "bufferView": picture, "mimeType": "image/png"}],
        "animations": [
            {
                "name": "swing",
                "samplers": [
                    {"input": beats, "output": bends, "interpolation": "LINEAR"},
                    {"input": beats, "output": steps, "interpolation": "STEP"},
                    {"input": beats, "output": slides, "interpolation": "CUBICSPLINE"},
                    {"input": beats, "output": swells, "interpolation": "LINEAR"},
                ],
                "channels": [
                    {"sampler": 0, "target": {"node": 2, "path": "rotation"}},
                    {"sampler": 1, "target": {"node": 1, "path": "rotation"}},
                    {"sampler": 2, "target": {"node": 2, "path": "translation"}},
                    {"sampler": 3, "target": {"node": 4, "path": "weights"}},
                ],
            },
            {
                "name": "nod",
                "samplers": [{"input": beats, "output": bends}],
                "channels": [{"sampler": 0, "target": {"node": 2, "path": "rotation"}}],
            },
        ],
    });
    edit(&mut b, &mut doc);
    b.finish(doc).unwrap()
}

fn scale_keys(b: &mut Buffer, doc: &mut serde_json::Value, node: usize, way: &str, sizes: &[P3]) {
    let output = floats(b, sizes.as_flattened(), 3);
    let clip = &mut doc["animations"][0];
    let input = clip["samplers"][0]["input"].clone();
    let samplers = clip["samplers"].as_array_mut().unwrap();
    samplers.push(json!({"input": input, "output": output, "interpolation": way}));
    let sampler = samplers.len() - 1;
    let channel = json!({"sampler": sampler, "target": {"node": node, "path": "scale"}});
    clip["channels"].as_array_mut().unwrap().push(channel);
}

type Scaling = fn(&mut Buffer, &mut serde_json::Value);

#[test]
fn joint_scales_play_as_the_file_says_and_again_after_export() {
    let cases: [(&str, Scaling); 7] = [
        ("even keys", |b, doc| {
            scale_keys(b, doc, 2, "LINEAR", &[[1.0; 3], [2.0; 3], [0.5; 3]]);
        }),
        ("uneven keys on parent and child", |b, doc| {
            scale_keys(b, doc, 1, "LINEAR", &[[1.0; 3], [2.0, 1.0, 0.5], [1.0, 3.0, 1.0]]);
            scale_keys(b, doc, 2, "STEP", &[[1.0, 2.0, 3.0], [1.0; 3], [0.5, 1.0, 1.0]]);
        }),
        ("spline keys", |b, doc| {
            let (flat, rise) = ([0.0; 3], [0.5, -0.5, 1.0]);
            let keys = [flat, [1.0; 3], rise, rise, [2.0, 1.0, 1.0], flat, flat, [1.0; 3], flat];
            scale_keys(b, doc, 2, "CUBICSPLINE", &keys);
        }),
        ("uneven scales at rest", |_, doc| {
            doc["nodes"][1]["scale"] = json!([1.0, 2.0, 0.5]);
            doc["nodes"][2]["scale"] = json!([3.0, 1.0, 1.0]);
        }),
        ("an uneven node above the skeleton", |b, doc| {
            doc["nodes"][0]["scale"] = json!([0.01, 0.02, 0.01]);
            scale_keys(b, doc, 2, "LINEAR", &[[1.0; 3], [2.0, 1.0, 1.0], [1.0; 3]]);
        }),
        ("mirrored joints", |b, doc| {
            doc["nodes"][0]["scale"] = json!([-0.01, 0.01, 0.01]);
            doc["nodes"][1]["scale"] = json!([1.0, -2.0, 1.0]);
            scale_keys(b, doc, 2, "LINEAR", &[[-1.0, 1.0, 1.0], [-2.0, 1.0, 1.0], [-1.0; 3]]);
        }),
        ("a joint that shrinks to nothing", |b, doc| {
            scale_keys(b, doc, 2, "LINEAR", &[[1.0; 3], [0.0; 3], [1.0; 3]]);
        }),
    ];
    for (name, edit) in cases {
        println!("{name}");
        let file = check(&arm_with(edit), 2.0e-3);
        assert!(file.unread.is_empty(), "{name}: {:?}", file.unread);
    }
}

#[test]
fn a_scaled_rig_turned_and_moved_plays_turned_and_moved() {
    let mut file = read_glb(&arm_with(|b, doc| {
        doc["nodes"][1]["scale"] = json!([1.0, 2.0, 0.5]);
        scale_keys(b, doc, 2, "LINEAR", &[[1.0; 3], [2.0, 1.0, 0.5], [1.0, 3.0, 1.0]]);
    }))
    .unwrap();
    let spin = turn(0, 90.0);
    let place = |p: P3| [p[0] + 3.0, -p[2], p[1] - 1.0];
    let before: Vec<_> = moments(&file).into_iter().map(|(c, t)| posed(&file, c, t)).collect();
    file.rig.transform(place, spin);
    file.mesh = file.mesh.transformed(place, false);
    for ((clip, t), before) in moments(&file).into_iter().zip(before) {
        let want: Vec<_> = before.iter().map(|f| f.map(|(p, uv)| (place(p), uv))).collect();
        let (p, _) = worst(&want, &posed(&file, clip, t));
        assert!(p < 1.0e-9, "clip {clip:?} at {t}: {p}");
    }
}

#[test]
fn normal_roughness_occlusion_and_glow_maps_are_carried_with_their_strengths() {
    let bytes = arm_with(|_, doc| {
        doc["textures"] = json!([{"source": 0, "sampler": 0}, {"source": 0}]);
        doc["materials"][0] = json!({
            "name": "skin",
            "pbrMetallicRoughness": {
                "baseColorTexture": {"index": 0},
                "metallicRoughnessTexture": {"index": 1},
            },
            "normalTexture": {"index": 0, "scale": 0.5},
            "occlusionTexture": {"index": 1, "strength": 0.25},
            "emissiveTexture": {"index": 1},
            "emissiveFactor": [1.0, 0.5, 0.25],
        });
        doc["materials"][1] = json!({"name": "steel", "normalTexture": {"index": 1}});
    });
    let file = read_glb(&bytes).unwrap();
    assert!(file.unread.is_empty(), "{:?}", file.unread);
    let back = read_glb(&exported(&file)).unwrap();
    let skin = file.mesh.parts.iter().position(|p| p == "skin").unwrap();
    assert_eq!(file.surfaces[skin].metal, Some((1.0, 1.0)));
    for file in [&file, &back] {
        let part = |name: &str| file.mesh.parts.iter().position(|p| p == name).unwrap();
        let maps = file.mesh.maps_of(part("skin")).unwrap();
        let strengths = [&maps.normal, &maps.metal_rough, &maps.occlusion, &maps.glow]
            .map(|m| m.as_ref().map(|m| m.strength));
        assert_eq!(strengths, [Some(0.5), Some(1.0), Some(0.25), Some(1.0)]);
        assert_eq!(maps.glow_colour, [1.0, 0.5, 0.25]);
        let normal = &maps.normal.as_ref().unwrap().texture;
        assert_eq!((normal.bytes.as_slice(), normal.wrap), (PNG, [10497, 33648]));
        let occlusion = &maps.occlusion.as_ref().unwrap().texture;
        assert!(Arc::ptr_eq(occlusion, &maps.metal_rough.as_ref().unwrap().texture));
        let steel = file.mesh.maps_of(part("steel")).unwrap();
        assert!(steel.normal.is_some() && steel.glow.is_none());
        assert!(file.mesh.texture_of(part("steel")).is_none());
        assert!(file.mesh.has_uvs());
    }
}

#[test]
fn a_map_on_other_uvs_is_named_as_not_read() {
    let bytes = arm_with(|b, doc| {
        let other = floats(b, &[0.5; 6], 2);
        doc["meshes"][1]["primitives"][0]["attributes"]["TEXCOORD_1"] = json!(other);
        doc["materials"][1]["occlusionTexture"] = json!({"index": 0, "texCoord": 1});
    });
    let file = read_glb(&bytes).unwrap();
    assert_eq!(file.unread, ["maps with their own UVs"]);
    assert!(file.mesh.maps.iter().all(Option::is_none));
}

#[test]
fn a_skinned_glb_plays_as_its_file_says_and_again_after_export() {
    let file = check(&arm(), 2.0e-3);
    assert!(file.unread.is_empty(), "{:?}", file.unread);
    let names: Vec<&str> = file.rig.bones.iter().map(|b| b.name.as_str()).collect();
    assert_eq!(names, ["upper", "lower", "root"]);
    assert_eq!(file.rig.bones[1].parent, Some(0));
    assert_eq!(file.rig.bones[0].tail, file.rig.bones[1].head);
    let clips: Vec<&str> = file.rig.clips.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(clips, ["swing", "nod"]);
    let morphs: Vec<(&str, f64)> = file.rig.morphs.iter().map(|m| (m.name.as_str(), m.weight)).collect();
    assert_eq!(morphs, [("wide", 0.5), ("tall", 0.0)]);
}

#[test]
fn a_glb_texture_is_carried_byte_for_byte_with_its_sampler() {
    let file = read_glb(&arm()).unwrap();
    for file in [&file, &read_glb(&exported(&file)).unwrap()] {
        assert_eq!(file.mesh.parts.len(), 3);
        let part = |name: &str| file.mesh.parts.iter().position(|p| p == name).unwrap();
        let skin = file.mesh.texture_of(part("skin")).unwrap();
        assert_eq!((skin.name.as_str(), skin.mime.as_str()), ("paint", "image/png"));
        assert_eq!(skin.bytes, PNG);
        assert_eq!(skin.wrap, [10497, 33648]);
        assert_eq!((skin.mag_filter, skin.min_filter), (Some(9728), None));
        assert_eq!((skin.alpha, skin.double_sided), (Alpha::Mask(0.25), true));
        let steel = file.mesh.texture_of(part("steel")).unwrap();
        assert_eq!((steel.alpha, steel.double_sided), (Alpha::Opaque, false));
    }
}

#[test]
#[ignore = "reads the GLB files in the folder GLB_SAMPLES names"]
fn glb_files_in_a_folder_play_as_they_say() {
    let folder = std::env::var("GLB_SAMPLES").expect("GLB_SAMPLES");
    for entry in std::fs::read_dir(folder).unwrap() {
        let path = entry.unwrap().path();
        let bytes = std::fs::read(&path).unwrap();
        let file = match read_glb(&bytes) {
            Ok(file) => file,
            Err(e) => {
                println!("{}: {e:#}", path.display());
                continue;
            }
        };
        let back = read_glb(&exported(&file)).unwrap();
        let (mut read, mut again) = ((0.0f64, 0.0f64), (0.0f64, 0.0f64));
        for (clip, t) in moments(&file) {
            let got = posed(&file, clip, t);
            let one = worst(&played(&bytes, clip, t), &got);
            let two = worst(&got, &posed(&back, clip, t));
            read = (read.0.max(one.0), read.1.max(one.1));
            again = (again.0.max(two.0), again.1.max(two.1));
        }
        println!(
            "{}: {} bones, {} clips, {} morphs, {} textures; read {:.1e} uv {:.1e}, exported {:.1e} uv {:.1e}; not read {:?}",
            path.file_name().unwrap().display(),
            file.rig.bones.len(),
            file.rig.clips.len(),
            file.rig.morphs.len(),
            file.mesh.textures.iter().flatten().count(),
            read.0,
            read.1,
            again.0,
            again.1,
            file.unread,
        );
    }
}

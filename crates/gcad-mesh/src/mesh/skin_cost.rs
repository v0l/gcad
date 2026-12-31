use super::quadric::{Quadric, error, plane_quadric, plus};
use super::rig::{Rig, Weights, blend_weights};
use super::{Mesh, P3, add, cross, dot, length, scale, sub};

const SAME_WEIGHT: f64 = 1.0e-9;

#[derive(Clone, Debug)]
pub struct Bends {
    heads: Vec<P3>,
    below: Weights,
}

#[derive(Clone, Debug)]
struct Drift {
    square: Quadric,
    slope: [P3; 3],
    offset: P3,
    area: f64,
}

pub struct BendCost {
    bends: Bends,
    drifts: Vec<Vec<(usize, Drift)>>,
    areas: Vec<f64>,
}

fn weight_of(list: &[(usize, f64)], joint: usize) -> f64 {
    list.iter()
        .find(|(j, _)| *j == joint)
        .map_or(0.0, |(_, w)| *w)
}

fn share_along(p: P3, a: P3, b: P3) -> f64 {
    let edge = sub(b, a);
    let square = dot(edge, edge);
    if square > 0.0 {
        (dot(sub(p, a), edge) / square).clamp(0.0, 1.0)
    } else {
        0.5
    }
}

impl Bends {
    pub fn of(rig: &Rig, mesh: &Mesh) -> Option<Bends> {
        let skin = rig.skin.as_ref().filter(|_| rig.skin_fits(mesh))?;
        let chains: Vec<Vec<(usize, f64)>> = (0..rig.bones.len())
            .map(|bone| {
                std::iter::successors(Some(bone), |&b| rig.bones[b].parent)
                    .take(rig.bones.len())
                    .map(|b| (b, 1.0))
                    .collect()
            })
            .collect();
        Some(Bends {
            heads: rig.bones.iter().map(|b| b.head).collect(),
            below: skin
                .iter()
                .map(|list| blend_weights(list.iter().map(|&(b, w)| (&chains[b][..], w))))
                .collect(),
        })
    }
}

impl Drift {
    fn linear(slope: [P3; 3], offset: P3, area: f64) -> Drift {
        let square = (0..3).fold([0.0; 10], |sum, k| {
            plus(&sum, &plane_quadric(slope[k], offset[k], area))
        });
        Drift {
            square,
            slope: slope.map(|row| scale(row, area)),
            offset: scale(offset, area),
            area,
        }
    }

    fn rigid(weight: f64, area: f64) -> Drift {
        let slope = [[weight, 0.0, 0.0], [0.0, weight, 0.0], [0.0, 0.0, weight]];
        Drift::linear(slope, [0.0; 3], area)
    }

    fn face(corners: [P3; 3], weights: [f64; 3], area: f64) -> Drift {
        let [a, b, c] = corners;
        let raw = cross(sub(b, a), sub(c, a));
        let normal = scale(raw, 1.0 / length(raw));
        let mean = weights.iter().sum::<f64>() / 3.0;
        let mut slope = [0, 1, 2].map(|k| scale(normal, mean * normal[k]));
        for i in 0..3 {
            let opposite = sub(corners[(i + 2) % 3], corners[(i + 1) % 3]);
            let rise = scale(cross(normal, opposite), 1.0 / length(raw));
            for k in 0..3 {
                slope[k] = add(slope[k], scale(rise, weights[i] * corners[i][k]));
            }
        }
        let offset = [0, 1, 2].map(|k| weights[0] * a[k] - dot(slope[k], a));
        Drift::linear(slope, offset, area)
    }

    fn plus(&self, other: &Drift) -> Drift {
        Drift {
            square: plus(&self.square, &other.square),
            slope: [0, 1, 2].map(|k| add(self.slope[k], other.slope[k])),
            offset: add(self.offset, other.offset),
            area: self.area + other.area,
        }
    }

    fn error(&self, p: P3, weight: f64) -> f64 {
        let at = scale(p, weight);
        let along: f64 = (0..3)
            .map(|k| at[k] * (dot(self.slope[k], p) + self.offset[k]))
            .sum();
        (error(&self.square, p) - 2.0 * along + self.area * dot(at, at)).max(0.0)
    }
}

impl BendCost {
    pub fn new(mesh: &Mesh, bends: &Bends, importance: impl Fn(u32) -> f64) -> BendCost {
        let n = mesh.positions.len();
        let mut bending: Vec<Vec<usize>> = vec![Vec::new(); n];
        for t in &mesh.triangles {
            let lists = t.map(|i| &bends.below[i as usize]);
            for &(joint, _) in lists.into_iter().flatten() {
                let w = lists.map(|list| weight_of(list, joint));
                if (w[0] - w[1]).abs().max((w[0] - w[2]).abs()) <= SAME_WEIGHT {
                    continue;
                }
                for &i in t {
                    if !bending[i as usize].contains(&joint) {
                        bending[i as usize].push(joint);
                    }
                }
            }
        }
        let mut areas = vec![0.0; n];
        let mut drifts: Vec<Vec<(usize, Drift)>> = bending
            .iter()
            .map(|joints| {
                joints
                    .iter()
                    .map(|&j| (j, Drift::rigid(0.0, 0.0)))
                    .collect()
            })
            .collect();
        for &t in &mesh.triangles {
            let corners = mesh.corners(t);
            let [a, b, c] = corners;
            let area = length(cross(sub(b, a), sub(c, a))) / 2.0;
            if area <= 0.0 {
                continue;
            }
            for i in t {
                let share = area * importance(i);
                areas[i as usize] += share;
                for (joint, drift) in &mut drifts[i as usize] {
                    let head = bends.heads[*joint];
                    let weights = t.map(|v| weight_of(&bends.below[v as usize], *joint));
                    let face = Drift::face(corners.map(|p| sub(p, head)), weights, share);
                    *drift = drift.plus(&face);
                }
            }
        }
        BendCost {
            bends: bends.clone(),
            drifts,
            areas,
        }
    }

    fn drift(&self, vertex: u32, joint: usize) -> Drift {
        let v = vertex as usize;
        self.drifts[v]
            .iter()
            .find(|(j, _)| *j == joint)
            .map(|(_, drift)| drift.clone())
            .unwrap_or_else(|| Drift::rigid(weight_of(&self.bends.below[v], joint), self.areas[v]))
    }

    fn joints(&self, a: u32, b: u32) -> Vec<usize> {
        let (wa, wb) = (&self.bends.below[a as usize], &self.bends.below[b as usize]);
        let mut out: Vec<usize> = [a, b]
            .iter()
            .flat_map(|&v| self.drifts[v as usize].iter().map(|(j, _)| *j))
            .chain(
                wa.iter()
                    .chain(wb)
                    .map(|(j, _)| *j)
                    .filter(|&j| (weight_of(wa, j) - weight_of(wb, j)).abs() > SAME_WEIGHT),
            )
            .collect();
        out.sort_unstable();
        out.dedup();
        out
    }

    fn weights_at(&self, positions: &[P3], a: u32, b: u32, p: P3) -> Vec<(usize, f64)> {
        let t = share_along(p, positions[a as usize], positions[b as usize]);
        let below = &self.bends.below;
        blend_weights([
            (&below[a as usize][..], 1.0 - t),
            (&below[b as usize][..], t),
        ])
    }

    pub fn place(&self, q: &Quadric, positions: &[P3], a: u32, b: u32, best: P3) -> (P3, f64) {
        let rest = |p: P3| error(q, p).max(0.0);
        let joined: Vec<(usize, Drift)> = self
            .joints(a, b)
            .into_iter()
            .map(|j| (j, self.drift(a, j).plus(&self.drift(b, j))))
            .collect();
        if joined.is_empty() {
            return (best, rest(best));
        }
        let (pa, pb) = (positions[a as usize], positions[b as usize]);
        [best, pa, scale(add(pa, pb), 0.5), pb]
            .into_iter()
            .map(|p| {
                let weights = self.weights_at(positions, a, b, p);
                let bent: f64 = joined
                    .iter()
                    .map(|(j, drift)| {
                        drift.error(sub(p, self.bends.heads[*j]), weight_of(&weights, *j))
                    })
                    .sum();
                (p, rest(p) + bent)
            })
            .min_by(|x, y| x.1.total_cmp(&y.1))
            .expect("four candidates")
    }

    pub fn merge(&mut self, positions: &[P3], a: u32, b: u32, p: P3) {
        let joined = self
            .joints(a, b)
            .into_iter()
            .map(|j| (j, self.drift(a, j).plus(&self.drift(b, j))))
            .collect();
        self.bends.below[a as usize] = self.weights_at(positions, a, b, p);
        self.drifts[a as usize] = joined;
        self.drifts[b as usize] = Vec::new();
        self.areas[a as usize] += self.areas[b as usize];
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CORNERS: [P3; 3] = [[1.0, 2.0, 3.0], [4.0, 2.5, 3.0], [1.5, 5.0, 4.0]];

    #[test]
    fn a_face_drift_is_zero_at_its_own_corners() {
        let weights = [0.1, 0.7, 0.4];
        let drift = Drift::face(CORNERS, weights, 2.0);
        for (p, w) in CORNERS.into_iter().zip(weights) {
            assert!(drift.error(p, w) < 1.0e-9);
            assert!(drift.error(p, w + 0.1) > 1.0e-3);
        }
    }

    #[test]
    fn a_face_that_moves_with_one_bone_drifts_like_a_rigid_piece() {
        let (face, rigid) = (Drift::face(CORNERS, [1.0; 3], 2.0), Drift::rigid(1.0, 2.0));
        for (p, w) in [([7.0, -2.0, 9.0], 1.0), ([1.0, 1.0, 1.0], 0.5)] {
            assert!((face.error(p, w) - rigid.error(p, w)).abs() < 1.0e-9);
        }
        assert!(face.error([7.0, -2.0, 9.0], 1.0) < 1.0e-9);
    }
}

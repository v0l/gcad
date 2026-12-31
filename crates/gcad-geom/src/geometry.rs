use monstertruck::meshing::prelude::*;
use monstertruck::modeling::*;

#[derive(Clone, Copy, Debug)]
pub struct Frame {
    pub origin: Point3,
    pub x: Vector3,
    pub y: Vector3,
    pub normal: Vector3,
}

impl Frame {
    pub fn from_normal(origin: Point3, normal: Vector3) -> Frame {
        let normal = normal.normalize();
        let (x, y) = if normal.z.abs() < 0.999 {
            let y = (Vector3::unit_z() - normal * normal.z).normalize();
            (y.cross(normal), y)
        } else {
            let x = Vector3::unit_x();
            (x, normal.cross(x))
        };
        Frame {
            origin,
            x,
            y,
            normal,
        }
    }

    pub fn named(name: &str) -> Option<Frame> {
        let normal = match name.to_ascii_uppercase().as_str() {
            "XY" => Vector3::unit_z(),
            "XZ" => -Vector3::unit_y(),
            "YZ" => Vector3::unit_x(),
            _ => return None,
        };
        Some(Frame::from_normal(Point3::origin(), normal))
    }

    pub fn at(&self, u: f64, v: f64) -> Point3 {
        self.origin + self.x * u + self.y * v
    }

    pub fn offset(&self, distance: f64) -> Frame {
        Frame {
            origin: self.origin + self.normal * distance,
            ..*self
        }
    }
}

#[derive(Clone, Debug)]
pub enum Profile {
    Rect {
        center: (f64, f64),
        width: f64,
        height: f64,
        radius: f64,
    },
    Circle {
        center: (f64, f64),
        diameter: f64,
    },
    Polygon {
        points: Vec<(f64, f64)>,
    },
    Slot {
        center: (f64, f64),
        length: f64,
        width: f64,
        angle: f64,
    },
    Ellipse {
        center: (f64, f64),
        rx: f64,
        ry: f64,
    },
    Path {
        start: (f64, f64),
        segments: Vec<Segment>,
    },
    Spline {
        points: Vec<(f64, f64)>,
    },
    Text {
        text: String,
        size: f64,
        at: (f64, f64),
    },
    Placed {
        inner: Box<Profile>,
        matrix: [f64; 6],
    },
}

pub fn place_2d(matrix: [f64; 6], (u, v): (f64, f64)) -> (f64, f64) {
    let [a, b, c, d, tx, ty] = matrix;
    (a * u + b * v + tx, c * u + d * v + ty)
}

pub fn compose_2d(outer: [f64; 6], inner: [f64; 6]) -> [f64; 6] {
    let [a, b, c, d, tx, ty] = outer;
    let [e, f, g, h, ux, uy] = inner;
    [
        a * e + b * g,
        a * f + b * h,
        c * e + d * g,
        c * f + d * h,
        a * ux + b * uy + tx,
        c * ux + d * uy + ty,
    ]
}

#[derive(Clone, Debug)]
pub enum Segment {
    Line((f64, f64)),
    Arc {
        to: (f64, f64),
        via: (f64, f64),
    },
    Cubic {
        to: (f64, f64),
        c1: (f64, f64),
        c2: (f64, f64),
    },
}

impl Segment {
    pub fn end(&self) -> (f64, f64) {
        match self {
            Segment::Line(to) | Segment::Arc { to, .. } | Segment::Cubic { to, .. } => *to,
        }
    }
}

impl Frame {
    pub fn local(&self, point: Point3) -> (f64, f64) {
        let d = point - self.origin;
        (d.dot(self.x), d.dot(self.y))
    }

    pub fn matrix(&self) -> Matrix4 {
        Matrix4::from_cols(
            self.x.extend(0.0),
            self.y.extend(0.0),
            self.normal.extend(0.0),
            self.origin.to_homogeneous(),
        )
    }
}

fn slot_wire(frame: &Frame, center: (f64, f64), length: f64, width: f64, angle: f64) -> Wire {
    let (c, s) = (angle.to_radians().cos(), angle.to_radians().sin());
    let r = width / 2.0;
    let half = length / 2.0 - r;
    let at = |u: f64, v: f64| frame.at(center.0 + u * c - v * s, center.1 + u * s + v * c);
    let v = builder::vertices([at(half, -r), at(half, r), at(-half, r), at(-half, -r)]);
    vec![
        builder::circle_arc(&v[0], &v[1], at(half + r, 0.0)),
        builder::line(&v[1], &v[2]),
        builder::circle_arc(&v[2], &v[3], at(-half - r, 0.0)),
        builder::line(&v[3], &v[0]),
    ]
    .into()
}

fn ellipse_wire(frame: &Frame, center: (f64, f64), rx: f64, ry: f64) -> Wire {
    let unit: Wire = primitive::circle(
        Point3::new(1.0, 0.0, 0.0),
        Point3::origin(),
        Vector3::unit_z(),
        4,
    );
    let placement = frame.matrix()
        * Matrix4::from_translation(Vector3::new(center.0, center.1, 0.0))
        * Matrix4::from_nonuniform_scale(rx, ry, 1.0);
    builder::transformed(&unit, placement)
}

fn path_wire(frame: &Frame, start: (f64, f64), segments: &[Segment]) -> Wire {
    let ends: Vec<(f64, f64)> = std::iter::once(start)
        .chain(segments.iter().map(Segment::end))
        .collect();
    let vertices = builder::vertices(ends[..segments.len()].iter().map(|&(u, v)| frame.at(u, v)));
    let count = vertices.len();
    segments
        .iter()
        .enumerate()
        .map(|(i, segment)| {
            let (from, to) = (&vertices[i], &vertices[(i + 1) % count]);
            match segment {
                Segment::Line(_) => builder::line(from, to),
                Segment::Arc { via, .. } => builder::circle_arc(from, to, frame.at(via.0, via.1)),
                Segment::Cubic { c1, c2, .. } => {
                    builder::bezier(from, to, vec![frame.at(c1.0, c1.1), frame.at(c2.0, c2.1)])
                }
            }
        })
        .collect()
}

fn spline_wire(frame: &Frame, points: &[(f64, f64)]) -> std::result::Result<Wire, String> {
    let closed: Vec<Point3> = points
        .iter()
        .chain(points.first())
        .map(|&(u, v)| frame.at(u, v))
        .collect();
    let n = closed.len();
    let degree = 3.min(n - 1);
    let knots = KnotVector::uniform_knot(degree, n - degree);
    let values: Vec<f64> = knots.iter().copied().collect();
    let parameter_points: Vec<(f64, Point3)> = closed
        .iter()
        .enumerate()
        .map(|(i, &p)| {
            (
                values[i + 1..=i + degree].iter().sum::<f64>() / degree as f64,
                p,
            )
        })
        .collect();
    let mut curve = BsplineCurve::try_interpolate(knots, parameter_points)
        .map_err(|e| format!("spline: {e}"))?;
    let tail = curve.cut(0.5);
    let start = builder::vertex(closed[0]);
    let middle = builder::vertex(tail.front());
    Ok(vec![
        Edge::new(&start, &middle, Curve::BsplineCurve(curve)),
        Edge::new(&middle, &start, Curve::BsplineCurve(tail)),
    ]
    .into())
}

fn text_wires(
    frame: &Frame,
    text: &str,
    size: f64,
    at: (f64, f64),
) -> std::result::Result<Vec<Wire>, String> {
    let face = ttf_parser::Face::parse(epaint_default_fonts::UBUNTU_LIGHT, 0)
        .map_err(|e| format!("font: {e}"))?;
    let options = text::TextOptions {
        scale: Some(size / face.units_per_em() as f64),
        y_flip: false,
        ..Default::default()
    };
    let wires = text::text_profile(&face, text, &options).map_err(|e| format!("text: {e}"))?;
    let placement = frame.matrix() * Matrix4::from_translation(Vector3::new(at.0, at.1, 0.0));
    Ok(wires
        .iter()
        .map(|wire| builder::transformed(wire, placement))
        .collect())
}

fn closed_polyline(points: &[Point3]) -> Wire {
    let vertices = builder::vertices(points.iter().copied());
    (0..vertices.len())
        .map(|i| builder::line(&vertices[i], &vertices[(i + 1) % vertices.len()]))
        .collect()
}

fn circle_wire(frame: &Frame, center: (f64, f64), radius: f64) -> Wire {
    let origin = frame.at(center.0, center.1);
    let seam = (frame.x + frame.y) * std::f64::consts::FRAC_1_SQRT_2;
    primitive::circle(origin + seam * radius, origin, frame.normal, 4)
}

fn rounded_rect(frame: &Frame, center: (f64, f64), width: f64, height: f64, radius: f64) -> Wire {
    let (hw, hh) = (width / 2.0, height / 2.0);
    let corners = [(1.0, -1.0), (1.0, 1.0), (-1.0, 1.0), (-1.0, -1.0)];
    let corner_center =
        |(sx, sy): (f64, f64)| (center.0 + sx * (hw - radius), center.1 + sy * (hh - radius));
    let points: Vec<Point3> = corners
        .iter()
        .enumerate()
        .flat_map(|(i, &(sx, sy))| {
            let (cx, cy) = corner_center((sx, sy));
            let on_horizontal = (cx, cy + sy * radius);
            let on_vertical = (cx + sx * radius, cy);
            let (start, end) = if i % 2 == 0 {
                (on_horizontal, on_vertical)
            } else {
                (on_vertical, on_horizontal)
            };
            [frame.at(start.0, start.1), frame.at(end.0, end.1)]
        })
        .collect();
    let vertices = builder::vertices(points.iter().copied());
    let count = vertices.len();
    (0..count)
        .map(|i| {
            let (from, to) = (&vertices[i], &vertices[(i + 1) % count]);
            if i % 2 == 0 {
                let (sx, sy) = corners[i / 2];
                let (cx, cy) = corner_center((sx, sy));
                let diagonal = std::f64::consts::FRAC_1_SQRT_2 * radius;
                builder::circle_arc(from, to, frame.at(cx + sx * diagonal, cy + sy * diagonal))
            } else {
                builder::line(from, to)
            }
        })
        .collect()
}

impl Profile {
    pub fn wires(&self, frame: &Frame) -> std::result::Result<Vec<Wire>, String> {
        Ok(match self {
            Profile::Slot {
                center,
                length,
                width,
                angle,
            } => vec![slot_wire(frame, *center, *length, *width, *angle)],
            Profile::Ellipse { center, rx, ry } => vec![ellipse_wire(frame, *center, *rx, *ry)],
            Profile::Path { start, segments } => vec![path_wire(frame, *start, segments)],
            Profile::Spline { points } => vec![spline_wire(frame, points)?],
            Profile::Text { text, size, at } => text_wires(frame, text, *size, *at)?,
            Profile::Placed { inner, matrix } => {
                let [a, b, c, d, tx, ty] = *matrix;
                let local = Matrix4::from_cols(
                    Vector4::new(a, c, 0.0, 0.0),
                    Vector4::new(b, d, 0.0, 0.0),
                    Vector4::new(0.0, 0.0, 1.0, 0.0),
                    Vector4::new(tx, ty, 0.0, 1.0),
                );
                let placement = frame.matrix()
                    * local
                    * frame.matrix().invert().ok_or("the plane is degenerate")?;
                let wires = inner.wires(frame)?;
                let mirrored = a * d - b * c < 0.0;
                wires
                    .iter()
                    .map(|wire| {
                        let moved = builder::transformed(wire, placement);
                        if mirrored { moved.inverse() } else { moved }
                    })
                    .collect()
            }
            other => vec![other.wire(frame)],
        })
    }

    pub fn wire(&self, frame: &Frame) -> Wire {
        match self {
            Profile::Rect {
                center,
                width,
                height,
                radius,
            } if *radius > 0.0 => rounded_rect(frame, *center, *width, *height, *radius),
            Profile::Rect {
                center,
                width,
                height,
                ..
            } => {
                let (hw, hh) = (width / 2.0, height / 2.0);
                let points = [(-hw, -hh), (hw, -hh), (hw, hh), (-hw, hh)]
                    .map(|(u, v)| frame.at(center.0 + u, center.1 + v));
                closed_polyline(&points)
            }
            Profile::Circle { center, diameter } => circle_wire(frame, *center, diameter / 2.0),
            Profile::Polygon { points } => {
                let points: Vec<Point3> = points.iter().map(|&(u, v)| frame.at(u, v)).collect();
                closed_polyline(&points)
            }
            other => other
                .wires(frame)
                .ok()
                .and_then(|mut wires| (wires.len() == 1).then(|| wires.remove(0)))
                .unwrap_or_default(),
        }
    }

    pub fn as_path(&self) -> Option<((f64, f64), Vec<Segment>)> {
        let closed = |points: &[(f64, f64)]| {
            let segments = points[1..]
                .iter()
                .chain(std::iter::once(&points[0]))
                .map(|p| Segment::Line(*p))
                .collect();
            Some((points[0], segments))
        };
        match self {
            Profile::Path { start, segments } => Some((*start, segments.clone())),
            Profile::Polygon { points } => closed(points),
            Profile::Rect {
                center,
                width,
                height,
                radius,
            } if *radius == 0.0 => {
                let (hw, hh) = (width / 2.0, height / 2.0);
                closed(
                    &[(-hw, -hh), (hw, -hh), (hw, hh), (-hw, hh)]
                        .map(|(u, v)| (center.0 + u, center.1 + v)),
                )
            }
            _ => None,
        }
    }

    pub fn inset(&self, delta: f64) -> std::result::Result<Profile, String> {
        match self {
            Profile::Rect {
                center,
                width,
                height,
                radius,
            } => {
                let rounded = *radius > 0.0;
                let (width, height, radius) = (
                    width - 2.0 * delta,
                    height - 2.0 * delta,
                    if rounded { radius - delta } else { 0.0 },
                );
                if width <= 0.0 || height <= 0.0 || (rounded && radius <= 0.0) {
                    return Err("the draft closes the rectangle or its corner radius".to_string());
                }
                Ok(Profile::Rect {
                    center: *center,
                    width,
                    height,
                    radius,
                })
            }
            Profile::Circle { center, diameter } => {
                let diameter = diameter - 2.0 * delta;
                if diameter <= 0.0 {
                    return Err("the draft closes the circle".to_string());
                }
                Ok(Profile::Circle {
                    center: *center,
                    diameter,
                })
            }
            Profile::Slot {
                center,
                length,
                width,
                angle,
            } => {
                let (length, width) = (length - 2.0 * delta, width - 2.0 * delta);
                if width <= 0.0 || length <= width {
                    return Err("the draft closes the slot".to_string());
                }
                Ok(Profile::Slot {
                    center: *center,
                    length,
                    width,
                    angle: *angle,
                })
            }
            Profile::Placed { inner, matrix } => Ok(Profile::Placed {
                inner: Box::new(inner.inset(delta)?),
                matrix: *matrix,
            }),
            Profile::Path { start, segments } => {
                let (start, segments) =
                    crate::offset::offset_path(*start, segments, &vec![delta; segments.len()])?;
                Ok(Profile::Path { start, segments })
            }
            Profile::Ellipse { .. } | Profile::Spline { .. } | Profile::Text { .. } => {
                Err("draft works on rect, circle, poly, slot and pen paths".to_string())
            }
            Profile::Polygon { points } => {
                let n = points.len();
                let area: f64 = (0..n)
                    .map(|i| {
                        points[i].0 * points[(i + 1) % n].1 - points[(i + 1) % n].0 * points[i].1
                    })
                    .sum();
                let inward = if area > 0.0 { 1.0 } else { -1.0 } * delta;
                let shifted_line = |i: usize| {
                    let (a, b) = (points[i], points[(i + 1) % n]);
                    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
                    let length = (dx * dx + dy * dy).sqrt();
                    let (nx, ny) = (-dy / length * inward, dx / length * inward);
                    ((a.0 + nx, a.1 + ny), (dx, dy))
                };
                let moved = (0..n)
                    .map(|i| {
                        let (p, d) = shifted_line((i + n - 1) % n);
                        let (q, e) = shifted_line(i);
                        let cross = d.0 * e.1 - d.1 * e.0;
                        if cross.abs() < 1.0e-12 {
                            return Err("polygon has a straight vertex".to_string());
                        }
                        let t = ((q.0 - p.0) * e.1 - (q.1 - p.1) * e.0) / cross;
                        Ok((p.0 + d.0 * t, p.1 + d.1 * t))
                    })
                    .collect::<std::result::Result<Vec<_>, _>>()?;
                Ok(Profile::Polygon { points: moved })
            }
        }
    }
}

pub fn curve_samples(curve: &Curve) -> Vec<Point3> {
    let (t0, t1) = curve.range_tuple();
    let along = |steps: usize| {
        (0..=steps)
            .map(|i| curve.subs(t0 + (t1 - t0) * i as f64 / steps as f64))
            .collect()
    };
    match curve {
        Curve::Line(_) => along(1),
        Curve::IntersectionCurve(intersection) => curve_samples(intersection.leader()),
        _ => along(32),
    }
}

pub fn bounds(solid: &Solid) -> BoundingBox<Point3> {
    let mut seen = std::collections::HashSet::new();
    solid
        .boundaries()
        .iter()
        .flat_map(|shell| shell.edge_iter())
        .filter(|edge| seen.insert(edge.id()))
        .flat_map(|edge| curve_samples(&edge.curve()))
        .collect()
}

pub fn mesh(solid: &Solid, tolerance: f64) -> PolygonMesh {
    let mut mesh = PolygonMesh::default();
    solid
        .boundaries()
        .iter()
        .for_each(|shell| mesh.merge(shell.robust_triangulation(tolerance).to_polygon()));
    mesh
}

pub fn mesh_tolerance(solid: &Solid) -> f64 {
    (bounds(solid).diameter() * 2.0e-4).max(1.0e-4)
}

pub fn clash_tolerance(solid: &Solid) -> f64 {
    let size = bounds(solid).diagonal();
    let mut sides = [size.x, size.y, size.z];
    sides.sort_by(f64::total_cmp);
    (sides[1] * 2.0e-4).max(1.0e-4)
}

pub fn volume(solid: &Solid) -> f64 {
    volume_at(solid, mesh_tolerance(solid))
}

pub fn volume_at(solid: &Solid, tolerance: f64) -> f64 {
    mesh(solid, tolerance).volume()
}

pub fn welded(mesh: &PolygonMesh) -> (Vec<Point3>, Vec<[usize; 3]>) {
    let scale = mesh.positions().iter().fold(1.0_f64, |m, p| {
        m.max(p.x.abs()).max(p.y.abs()).max(p.z.abs())
    });
    let step = scale * 1.0e-9;
    let mut index: std::collections::HashMap<[i64; 3], usize> = Default::default();
    let mut points = Vec::new();
    let remap: Vec<usize> = mesh
        .positions()
        .iter()
        .map(|p| {
            let key = [p.x, p.y, p.z].map(|c| (c / step).round() as i64);
            *index.entry(key).or_insert_with(|| {
                points.push(*p);
                points.len() - 1
            })
        })
        .collect();
    let mut triangles: Vec<[usize; 3]> = mesh
        .faces()
        .triangle_iter()
        .map(|t| t.map(|v| remap[v.pos]))
        .filter(|[a, b, c]| a != b && b != c && a != c)
        .collect();
    drop_loose_slivers(&points, &mut triangles, scale * 1.0e-7);
    (points, triangles)
}

fn drop_loose_slivers(points: &[Point3], triangles: &mut Vec<[usize; 3]>, tolerance: f64) {
    let edges: std::collections::HashSet<(usize, usize)> = triangles
        .iter()
        .flat_map(|&[a, b, c]| [(a, b), (b, c), (c, a)])
        .collect();
    triangles.retain(|&[a, b, c]| {
        let joined = [(b, a), (c, b), (a, c)].iter().any(|e| edges.contains(e));
        let (u, v) = (points[b] - points[a], points[c] - points[a]);
        let longest = u.magnitude().max(v.magnitude()).max((u - v).magnitude());
        joined || u.cross(v).magnitude() > longest * tolerance
    });
}

pub fn ray_hits(mesh: &PolygonMesh, origin: Point3, direction: Vector3) -> Vec<(f64, Vector3)> {
    let positions = mesh.positions();
    mesh.faces()
        .triangle_iter()
        .filter_map(|triangle| {
            let [a, b, c] = triangle.map(|v| positions[v.pos]);
            let (e1, e2) = (b - a, c - a);
            let p = direction.cross(e2);
            let det = e1.dot(p);
            if det.abs() < 1.0e-14 {
                return None;
            }
            let s = origin - a;
            let u = s.dot(p) / det;
            let q = s.cross(e1);
            let v = direction.dot(q) / det;
            let eps = 1.0e-9;
            if u < -eps || v < -eps || u + v > 1.0 + eps {
                return None;
            }
            Some((e2.dot(q) / det, e1.cross(e2).normalize()))
        })
        .collect()
}

fn column_spans(
    triangles: &[[Point3; 3]],
    bins: &[Vec<usize>],
    cell: usize,
    (x, y): (f64, f64),
) -> Vec<(f64, f64)> {
    let mut hits: Vec<f64> = bins[cell]
        .iter()
        .filter_map(|&t| {
            let [a, b, c] = triangles[t];
            let d = (b.x - a.x) * (c.y - a.y) - (b.y - a.y) * (c.x - a.x);
            if d.abs() < 1.0e-14 {
                return None;
            }
            let u = ((x - a.x) * (c.y - a.y) - (y - a.y) * (c.x - a.x)) / d;
            let v = ((b.x - a.x) * (y - a.y) - (b.y - a.y) * (x - a.x)) / d;
            (u >= 0.0 && v >= 0.0 && u + v <= 1.0)
                .then_some(a.z + u * (b.z - a.z) + v * (c.z - a.z))
        })
        .collect();
    hits.sort_by(f64::total_cmp);
    hits.as_chunks::<2>()
        .0
        .iter()
        .map(|pair| (pair[0], pair[1]))
        .collect()
}

pub struct Meshed {
    triangles: Vec<[Point3; 3]>,
    bounds: BoundingBox<Point3>,
    volume: f64,
}

fn flat_extent(tri: &[Point3; 3]) -> (f64, f64, f64, f64) {
    (
        tri.iter().map(|p| p.x).fold(f64::INFINITY, f64::min),
        tri.iter().map(|p| p.x).fold(f64::NEG_INFINITY, f64::max),
        tri.iter().map(|p| p.y).fold(f64::INFINITY, f64::min),
        tri.iter().map(|p| p.y).fold(f64::NEG_INFINITY, f64::max),
    )
}

impl Meshed {
    pub fn volume(&self) -> f64 {
        self.volume
    }

    pub fn triangles(&self) -> &[[Point3; 3]] {
        &self.triangles
    }

    pub fn bounds(&self) -> &BoundingBox<Point3> {
        &self.bounds
    }

    fn from_triangles(triangles: Vec<[Point3; 3]>) -> Meshed {
        Meshed {
            bounds: triangles.iter().flatten().copied().collect(),
            volume: triangles
                .iter()
                .map(|[a, b, c]| a.to_vec().dot(b.to_vec().cross(c.to_vec())) / 6.0)
                .sum(),
            triangles,
        }
    }

    pub fn transformed(&self, m: Matrix4) -> Meshed {
        Meshed::from_triangles(
            self.triangles
                .iter()
                .map(|t| t.map(|p| m.transform_point(p)))
                .collect(),
        )
    }

    fn apart(&self, other: &Meshed) -> bool {
        boxes_apart(&self.bounds, &other.bounds)
    }

    pub fn bounds_moved(&self, m: Matrix4) -> BoundingBox<Point3> {
        let (lo, hi) = (self.bounds.min(), self.bounds.max());
        (0..8)
            .map(|k| {
                let pick = |bit: usize, axis: usize| {
                    if k >> bit & 1 == 0 {
                        lo[axis]
                    } else {
                        hi[axis]
                    }
                };
                m.transform_point(Point3::new(pick(0, 0), pick(1, 1), pick(2, 2)))
            })
            .collect()
    }

    pub fn clash(&self, other: &Meshed) -> Option<f64> {
        if self.apart(other) {
            return None;
        }
        let shared = overlap_of(self, other, 96);
        (shared > 1.0e-6 * self.volume.abs().max(1.0)).then_some(shared)
    }
}

pub fn boxes_apart(a: &BoundingBox<Point3>, b: &BoundingBox<Point3>) -> bool {
    (0..3).any(|k| a.max()[k] < b.min()[k] || b.max()[k] < a.min()[k])
}

pub fn clashes(meshes: &[std::sync::Arc<Meshed>]) -> Vec<(usize, usize, f64)> {
    use rayon::prelude::*;
    let pairs: Vec<(usize, usize)> = (0..meshes.len())
        .flat_map(|i| (i + 1..meshes.len()).map(move |j| (i, j)))
        .filter(|&(i, j)| !meshes[i].apart(&meshes[j]))
        .collect();
    pairs
        .into_par_iter()
        .filter_map(|(i, j)| meshes[i].clash(&meshes[j]).map(|v| (i, j, v)))
        .collect()
}

type MeshKey = Vec<(monstertruck::topology::FaceId<Surface>, bool)>;

#[derive(Default)]
struct MeshCache {
    entries: std::collections::HashMap<MeshKey, (Solid, std::sync::Arc<Meshed>)>,
    triangles: usize,
}

static MESHES: std::sync::LazyLock<std::sync::Mutex<MeshCache>> =
    std::sync::LazyLock::new(Default::default);

const CACHED_TRIANGLES: usize = 8_000_000;

fn mesh_key(solid: &Solid) -> MeshKey {
    solid
        .boundaries()
        .iter()
        .flat_map(|shell| shell.face_iter())
        .map(|face| (face.id(), face.orientation()))
        .collect()
}

pub fn meshed_all(solids: &[&Solid]) -> Vec<std::sync::Arc<Meshed>> {
    use rayon::prelude::*;
    use std::sync::Arc;
    let keys: Vec<MeshKey> = solids.iter().map(|s| mesh_key(s)).collect();
    let found: Vec<Option<Arc<Meshed>>> = {
        let cache = MESHES.lock().unwrap_or_else(|e| e.into_inner());
        keys.iter()
            .map(|key| cache.entries.get(key).map(|(_, m)| m.clone()))
            .collect()
    };
    let made: Vec<Arc<Meshed>> = solids
        .par_iter()
        .zip(found)
        .map(|(solid, found)| found.unwrap_or_else(|| Arc::new(Meshed::new(solid))))
        .collect();
    let mut cache = MESHES.lock().unwrap_or_else(|e| e.into_inner());
    let wanted: std::collections::HashSet<&MeshKey> = keys.iter().collect();
    let adding: usize = made.iter().map(|mesh| mesh.triangles.len()).sum();
    if cache.triangles + adding > CACHED_TRIANGLES {
        cache.entries.retain(|key, _| wanted.contains(key));
        cache.triangles = cache.entries.values().map(|(_, m)| m.triangles.len()).sum();
    }
    for ((solid, key), mesh) in solids.iter().zip(&keys).zip(&made) {
        if key.is_empty() || cache.entries.contains_key(key) {
            continue;
        }
        cache.triangles += mesh.triangles.len();
        cache
            .entries
            .insert(key.clone(), ((*solid).clone(), mesh.clone()));
    }
    made
}

impl Meshed {
    pub fn new(solid: &Solid) -> Meshed {
        let mesh = mesh(solid, clash_tolerance(solid));
        let positions = mesh.positions();
        Meshed::from_triangles(
            mesh.faces()
                .triangle_iter()
                .map(|t| t.map(|v| positions[v.pos]))
                .collect(),
        )
    }
}

pub fn overlap_volume(a: &Solid, b: &Solid, per_side: usize) -> f64 {
    overlap_of(&Meshed::new(a), &Meshed::new(b), per_side)
}

pub fn overlap_of(ma: &Meshed, mb: &Meshed, per_side: usize) -> f64 {
    let (ba, bb) = (ma.bounds, mb.bounds);
    let (x0, y0) = (ba.min().x.max(bb.min().x), ba.min().y.max(bb.min().y));
    let (x1, y1) = (ba.max().x.min(bb.max().x), ba.max().y.min(bb.max().y));
    let (z0, z1) = (ba.min().z.max(bb.min().z), ba.max().z.min(bb.max().z));
    if x1 <= x0 || y1 <= y0 || z1 <= z0 {
        return 0.0;
    }
    let n = per_side;
    let (dx, dy) = ((x1 - x0) / n as f64, (y1 - y0) / n as f64);
    let prepare = |mesh: &Meshed| {
        let mut bins = vec![Vec::new(); n * n];
        for (index, tri) in mesh.triangles.iter().enumerate() {
            let range = |lo: f64, hi: f64, start: f64, step: f64| {
                let a = (((lo - start) / step).floor().max(0.0) as usize).min(n - 1);
                let b = (((hi - start) / step).floor().max(0.0) as usize).min(n - 1);
                a..=b
            };
            let (lx, hx, ly, hy) = flat_extent(tri);
            if hx < x0 || lx > x1 || hy < y0 || ly > y1 {
                continue;
            }
            for i in range(lx, hx, x0, dx) {
                for j in range(ly, hy, y0, dy) {
                    bins[i * n + j].push(index);
                }
            }
        }
        bins
    };
    let (ta, tb) = (&ma.triangles, &mb.triangles);
    let (bins_a, bins_b) = (prepare(ma), prepare(mb));
    let mut total = 0.0;
    for i in 0..n {
        for j in 0..n {
            let point = (
                x0 + dx * (i as f64 + 0.5 + 1.0e-7 * std::f64::consts::E),
                y0 + dy * (j as f64 + 0.5 + 1.0e-7 * std::f64::consts::PI),
            );
            let (sa, sb) = (
                column_spans(ta, &bins_a, i * n + j, point),
                column_spans(tb, &bins_b, i * n + j, point),
            );
            let shared: f64 = sa
                .iter()
                .flat_map(|p| {
                    sb.iter()
                        .map(move |q| (p.1.min(q.1).min(z1) - p.0.max(q.0).max(z0)).max(0.0))
                })
                .sum();
            total += shared * dx * dy;
        }
    }
    total
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stray_flat_triangle_does_not_open_a_closed_mesh() {
        let positions = [
            [0.0, 0.0, 0.0],
            [1000.0, 0.0, 0.0],
            [0.0, 1000.0, 0.0],
            [0.0, 0.0, 1000.0],
            [2000.0, 0.0, 0.0],
            [2000.0, 500.0, 500.0],
            [2000.0, 1000.0, 1000.0],
        ]
        .map(|[x, y, z]| Point3::new(x, y, z))
        .to_vec();
        let faces = [[0, 2, 1], [0, 1, 3], [1, 2, 3], [0, 3, 2], [4, 6, 5]]
            .map(|t: [usize; 3]| t.map(Into::into));
        let mesh = PolygonMesh::new(
            StandardAttributes {
                positions,
                uv_coords: Vec::new(),
                normals: Vec::new(),
            },
            Faces::from_tri_and_quad_faces(faces.to_vec(), Vec::new()),
        );
        assert_eq!(welded(&mesh).1.len(), 4);
    }
}

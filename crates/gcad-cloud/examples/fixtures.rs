use gcad_cloud::{Cloud, Layout, Point, Pose, e57, las, ply, xyz};
use std::path::Path;

struct Noise(u64);

impl Noise {
    fn next(&mut self) -> f64 {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        ((self.0 >> 11) as f64 / (1u64 << 53) as f64) * 2.0 - 1.0
    }
}

fn cube_surface(side: f64, step: f64, noise: f64, rng: &mut Noise) -> Cloud {
    let n = (side / step).round() as usize;
    let layout = Layout {
        normals: true,
        colours: true,
        intensity: true,
        classes: true,
        deviation: false,
    };
    let mut cloud = Cloud::with_layout(layout, 6 * (n + 1) * (n + 1));
    type Face = (usize, f64, [f32; 3], [u8; 3], u8);
    let faces: [Face; 6] = [
        (0, 0.0, [-1.0, 0.0, 0.0], [220, 60, 60], 1),
        (0, side, [1.0, 0.0, 0.0], [60, 220, 60], 1),
        (1, 0.0, [0.0, -1.0, 0.0], [60, 60, 220], 1),
        (1, side, [0.0, 1.0, 0.0], [220, 220, 60], 1),
        (2, 0.0, [0.0, 0.0, -1.0], [60, 220, 220], 2),
        (2, side, [0.0, 0.0, 1.0], [220, 60, 220], 6),
    ];
    for (axis, at, normal, colour, class) in faces {
        let (a, b) = ((axis + 1) % 3, (axis + 2) % 3);
        for i in 0..=n {
            for j in 0..=n {
                let mut p = [0.0; 3];
                p[axis] = at;
                p[a] = i as f64 * step;
                p[b] = j as f64 * step;
                let edge = i == 0 || j == 0 || i == n || j == n;
                if noise > 0.0 && !edge {
                    p[axis] += noise * rng.next();
                }
                let mut point = Point::at(p);
                point.normal = Some(normal);
                point.colour = Some(colour);
                point.intensity = Some(((p[0] + p[1] + p[2]) / (3.0 * side)).clamp(0.0, 1.0) as f32);
                point.class = Some(class);
                cloud.push(point);
            }
        }
    }
    cloud
}

fn moved(cloud: &Cloud, by: [f64; 3]) -> Cloud {
    let mut out = cloud.clone();
    out.positions.iter_mut().for_each(|p| {
        (0..3).for_each(|k| p[k] += by[k]);
    });
    out
}

fn scanner_sphere(radius: f64, rings: usize, sectors: usize) -> String {
    let mut vertices = Vec::new();
    for r in 0..=rings {
        let phi = std::f64::consts::PI * r as f64 / rings as f64;
        for s in 0..sectors {
            let theta = std::f64::consts::TAU * s as f64 / sectors as f64;
            let p = [
                radius * phi.sin() * theta.cos(),
                radius * phi.sin() * theta.sin(),
                radius * phi.cos(),
            ];
            let colour = [
                (127.5 + 127.5 * theta.cos()) as u8,
                (255.0 * r as f64 / rings as f64) as u8,
                (127.5 + 127.5 * theta.sin()) as u8,
            ];
            vertices.push((p, colour));
        }
    }
    let mut faces = Vec::new();
    for r in 0..rings {
        for s in 0..sectors {
            let a = (r * sectors + s) as u32;
            let b = (r * sectors + (s + 1) % sectors) as u32;
            let c = ((r + 1) * sectors + s) as u32;
            let d = ((r + 1) * sectors + (s + 1) % sectors) as u32;
            if r > 0 {
                faces.push([a, c, b]);
            }
            if r + 1 < rings {
                faces.push([b, c, d]);
            }
        }
    }
    let mut text = format!(
        "ply\nformat ascii 1.0\ncomment scanner style mesh with vertex colours\nelement vertex {}\nproperty float x\nproperty float y\nproperty float z\nproperty uchar red\nproperty uchar green\nproperty uchar blue\nelement face {}\nproperty list uchar int vertex_indices\nend_header\n",
        vertices.len(),
        faces.len()
    );
    for (p, c) in &vertices {
        text.push_str(&format!("{:.4} {:.4} {:.4} {} {} {}\n", p[0], p[1], p[2], c[0], c[1], c[2]));
    }
    for f in &faces {
        text.push_str(&format!("3 {} {} {}\n", f[0], f[1], f[2]));
    }
    text
}

fn main() -> anyhow::Result<()> {
    let dir = std::env::args().nth(1).unwrap_or_else(|| "tests/fixtures/clouds".into());
    let dir = Path::new(&dir);
    std::fs::create_dir_all(dir)?;
    std::fs::write(dir.join("scanner_mesh.ply"), scanner_sphere(10.0, 40, 80))?;
    let mut rng = Noise(7);
    let cube = cube_surface(20.0, 1.0, 0.05, &mut rng);
    let mut ascii = Vec::new();
    ply::write_ascii(&cube, &mut ascii)?;
    std::fs::write(dir.join("cube_ascii.ply"), ascii)?;
    ply::write(&cube, &mut std::fs::File::create(dir.join("cube_binary.ply"))?)?;
    xyz::write(&cube, &mut std::fs::File::create(dir.join("cube.xyz"))?)?;

    let sparse = cube_surface(20.0, 4.0, 0.0, &mut rng);
    let mut second = sparse.clone();
    second.scans.iter_mut().for_each(|s| *s = 2);
    e57::write(
        &dir.join("two_scans.e57"),
        &[
            (&sparse, Pose::default()),
            (
                &second,
                Pose {
                    rotation: [
                        std::f64::consts::FRAC_1_SQRT_2,
                        0.0,
                        0.0,
                        std::f64::consts::FRAC_1_SQRT_2,
                    ],
                    translation: [100.0, 50.0, 0.0],
                },
            ),
        ],
    )?;

    let survey = moved(&cube_surface(20.0, 2.0, 0.0, &mut rng), [500000.0, 4000000.0, 0.0]);
    las::write(&dir.join("survey.las"), &survey, 0.001)?;
    las::write(&dir.join("survey.laz"), &survey, 0.001)?;
    Ok(())
}

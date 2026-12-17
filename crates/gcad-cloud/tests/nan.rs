use gcad_cloud::cloud::Cloud;
use gcad_cloud::ops::IDENTITY;
use gcad_cloud::register::{Settings, coarse, icp};
use gcad_cloud::segment::{Ground, classify_ground};

fn pair() -> Cloud {
    Cloud::from_positions(vec![[0.0; 3], [1.0; 3], [2.0, 0.0, 1.0]])
}

#[test]
fn ball_pivoting_refuses_a_nan_radius() {
    let mut cloud = pair();
    cloud.normals = Some(vec![[0.0, 0.0, 1.0]; 3]);
    assert!(gcad_cloud::pivot::ball_pivoting(&cloud, &[f64::NAN]).is_err());
    assert!(gcad_cloud::pivot::ball_pivoting(&cloud, &[1.0, f64::NAN]).is_err());
}

#[test]
fn icp_refuses_a_nan_max_distance() {
    let settings = Settings {
        plane: false,
        max_dist: f64::NAN,
        iters: 5,
        trim: 1.0,
    };
    assert!(icp(&pair(), &pair(), IDENTITY, &settings).is_err());
}

#[test]
fn coarse_registration_refuses_a_nan_voxel() {
    assert!(coarse(&pair(), &pair(), f64::NAN, 1).is_err());
}

#[test]
fn ground_classification_refuses_nan_cell_and_tolerance() {
    let cloud = pair();
    let ground = |cell, tol| Ground {
        cell,
        tol,
        slope: 0.5,
    };
    assert!(classify_ground(&cloud, &ground(f64::NAN, 0.1)).is_err());
    assert!(classify_ground(&cloud, &ground(1.0, f64::NAN)).is_err());
}

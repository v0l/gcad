mod common;

use common::*;

const HOUSE: &str = "units mm\nbuilding \"Test house\" north=20 datum=0\nlevel L0 0 \"Ground\"\nlevel L1 2700 \"First\"\ngrid A x=0\ngrid B x=8000\ngrid 1 y=0\ngrid 2 y=6000\nwall_type ext brick:100 pir:100 block:100\nouter: wall A1 B1 B2 A2 closed type=ext base=L0 top=L1 justify=outside\n";
const PROFILE: &str = "plane XZ\npoly 0,2700 2000,4700 4000,2700\n";
const SCAN: &str = "scan: cloud_synthetic two_cylinders r=5 spacing=30 noise=0.1 count=4000\n";
const ROOF: &str = "r1: roof outer type=gable pitch=45 overhang=300 thickness=200 ridge=x base=L1\n";

fn refused(source: &str, expected: &str) {
    let message = failure(source);
    assert!(message.contains(expected), "{message}");
}

#[test]
fn a_roof_refuses_a_nan_thickness() {
    refused(
        &format!("{HOUSE}r1: roof outer type=gable pitch=45 overhang=0 thickness=0/0 base=L1"),
        "thickness must be above zero",
    );
}

#[test]
fn a_roof_extrusion_refuses_a_nan_length_and_thickness() {
    refused(&format!("{PROFILE}r1: roof extrude 0/0 thickness=200"), "length must be above zero");
    refused(&format!("{PROFILE}r1: roof extrude 3000 thickness=0/0"), "thickness must be above zero");
}

#[test]
fn a_gutter_refuses_a_nan_width() {
    refused(
        &format!("{HOUSE}{ROOF}gu: gutter along=r1.eave.1 w=0/0 slope=0.005"),
        "w= must be above zero",
    );
}

#[test]
fn a_downpipe_refuses_a_nan_diameter() {
    refused(
        &format!("{HOUSE}{ROOF}gu: gutter along=r1.eave.1 w=100 slope=0.005\ndp: downpipe from=gu.end d=0/0 to=L0"),
        "d= above zero",
    );
}

#[test]
fn a_parapet_refuses_a_nan_height() {
    refused(
        &format!("{HOUSE}r1: roof outer type=flat thickness=200 base=L1\npa: parapet outer h=0/0 coping=50"),
        "h= must be above zero",
    );
}

#[test]
fn cloud_ops_refuse_nan_arguments() {
    refused(&format!("{SCAN}fit scan plane tol=0/0 into=f all max=2"), "`tol` must be positive");
    refused(&format!("{SCAN}slice scan plane=XY thickness=0/0 into=s"), "`thickness` must be positive");
    refused(&format!("{SCAN}deviation scan to=scan max=0/0 into=d"), "`max` must be positive");
    refused(&format!("{SCAN}deviation scan to=scan max=0.5 fine=0/0 into=d"), "`fine` must be positive");
}

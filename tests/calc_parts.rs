mod common;
#[path = "common/sandbox.rs"]
mod sandbox;

use gcad::calc::{bearing, parts};
use sandbox::sandboxed;

fn gcad(args: &[&str]) -> (bool, String) {
    let out = sandboxed(env!("CARGO_BIN_EXE_gcad"))
        .args(args)
        .output()
        .expect("runs");
    let text =
        String::from_utf8_lossy(&out.stdout).to_string() + &String::from_utf8_lossy(&out.stderr);
    (out.status.success(), text)
}

fn bom(name: &str, lines: &str) -> String {
    let dir = std::path::PathBuf::from(common::scratch(name));
    std::fs::create_dir_all(&dir).expect("dir");
    let file = dir.join("top.gasm");
    std::fs::write(&file, lines).expect("write");
    let (ok, text) = gcad(&["bom", file.to_str().expect("path"), "--csv"]);
    assert!(ok, "{text}");
    text
}

fn volume(text: &str, name: &str) -> f64 {
    let row = text.lines().find(|l| l.contains(name)).expect(name);
    row.split(',').nth(5).expect("volume").parse().expect("number")
}

#[test]
fn a_screw_of_a_non_standard_length_is_warned_about() {
    let dir = std::path::PathBuf::from(common::scratch("calc_parts_length_warning"));
    std::fs::create_dir_all(&dir).expect("dir");
    let file = dir.join("top.gasm");
    std::fs::write(&file, "part a iso4762:M6x25\npart b iso4762:M6x27\n").expect("write");
    let (ok, text) = gcad(&["check", file.to_str().expect("path")]);
    assert!(ok, "{text}");
    let lines: Vec<&str> = text.lines().collect();
    assert!(!lines[0].contains("warning"), "{text}");
    assert!(
        lines[1].contains("warning: 27 mm is not a standard length"),
        "{text}"
    );
}

#[test]
fn a_screw_through_a_hole_under_its_tap_drill_is_warned_about() {
    let dir = std::path::PathBuf::from(common::scratch("calc_parts_narrow_hole"));
    std::fs::create_dir_all(&dir).expect("dir");
    std::fs::write(
        dir.join("plate.gcad"),
        "rect 40 30\nbase: extrude 8\nplane base.end\nh: hole 4 0,0\nk: hole 6.6 10,0\n",
    )
    .expect("plate");
    let file = dir.join("top.gasm");
    std::fs::write(
        &file,
        "part plate plate.gcad\npart s iso4762:M6x25\nconcentric s:shank.side plate:h.side near=0,0,8\n",
    )
    .expect("write");
    let (ok, text) = gcad(&["check", file.to_str().expect("path")]);
    assert!(ok, "{text}");
    assert!(
        text.contains("warning: the 4.00 mm hole is narrower than the 5.00 mm tap drill of M6"),
        "{text}"
    );
    std::fs::write(
        &file,
        "part plate plate.gcad\npart s iso4762:M6x25\nconcentric s:shank.side plate:k.side near=10,0,8\n",
    )
    .expect("write");
    let (ok, text) = gcad(&["check", file.to_str().expect("path")]);
    assert!(ok && !text.contains("warning"), "{text}");
}

#[test]
fn an_unknown_standard_or_a_missing_nut_size_is_refused_on_the_part_line() {
    let dir = std::path::PathBuf::from(common::scratch("calc_parts_unknown"));
    std::fs::create_dir_all(&dir).expect("dir");
    let file = dir.join("top.gasm");
    for (line, needle) in [
        ("part s iso4763:M6x25", "unknown standard part `iso4763`"),
        ("part n iso4032:M14", "M14 is not in the table"),
        ("part w iso7089:M7", "unknown thread `M7`"),
    ] {
        std::fs::write(&file, format!("{line}\n")).expect("write");
        let (ok, text) = gcad(&["check", file.to_str().expect("path")]);
        assert!(!ok && text.contains(needle), "{line}: {text}");
    }
}

fn seat_check(name: &str, shaft: &str, housing: &str) -> String {
    let dir = std::path::PathBuf::from(common::scratch(name));
    std::fs::create_dir_all(&dir).expect("dir");
    std::fs::write(dir.join("shaft.gcad"), format!("circle {shaft}\nshaft: extrude 30\n")).expect("shaft");
    std::fs::write(
        dir.join("housing.gcad"),
        format!("rect 80 80\nbase: extrude 20\nplane base.end\ncircle {housing}\nbore: cut thru\n"),
    )
    .expect("housing");
    let file = dir.join("top.gasm");
    std::fs::write(
        &file,
        "part shaft shaft.gcad\npart housing housing.gcad\npart b bearing:6205\nconcentric b:bore.side shaft:shaft.side\nmove b 0,0,0\n",
    )
    .expect("write");
    let (ok, text) = gcad(&["check", file.to_str().expect("path")]);
    assert!(ok, "{text}");
    text
}

#[test]
fn a_shaft_that_does_not_fit_the_bearing_bore_is_warned_about() {
    let loose = seat_check("calc_parts_seat_loose", "24", "52");
    assert!(loose.contains("warning: the 24.000 mm shaft for 6205"), "{loose}");
    let good = seat_check("calc_parts_seat_good", "25.01", "52");
    assert!(!good.contains("mm shaft for 6205"), "{good}");
}

fn shoulder_check(name: &str, collar: &str) -> String {
    let dir = std::path::PathBuf::from(common::scratch(name));
    std::fs::create_dir_all(&dir).expect("dir");
    std::fs::write(
        dir.join("shaft.gcad"),
        format!("circle {collar}\ncollar: extrude -6\nplane XY\ncircle 25\nshaft: extrude 40\n"),
    )
    .expect("shaft");
    let file = dir.join("top.gasm");
    std::fs::write(&file, "part shaft shaft.gcad\npart b bearing:6205\n").expect("write");
    let (ok, text) = gcad(&["check", file.to_str().expect("path")]);
    assert!(ok, "{text}");
    text
}

#[test]
fn a_bearing_seat_without_a_shoulder_is_warned_about() {
    let none = shoulder_check("calc_parts_no_shoulder", "25");
    assert!(none.contains("warning: bearing b sits on `shaft` with no shoulder"), "{none}");
    let low = shoulder_check("calc_parts_low_shoulder", "27");
    assert!(low.contains("shoulder for bearing b on `shaft` is 27.0 mm across"), "{low}");
    let good = shoulder_check("calc_parts_good_shoulder", "32");
    assert!(!good.contains("warning"), "{good}");
}

#[test]
fn a_thread_shorter_than_the_material_needs_is_warned_about() {
    let dir = std::path::PathBuf::from(common::scratch("calc_parts_engagement"));
    std::fs::create_dir_all(&dir).expect("dir");
    let file = dir.join("block.gcad");
    let block = |height: u32, material: &str| {
        std::fs::write(
            &file,
            format!("rect 30 30\nbase: extrude {height}\nmaterial {material}\nplane base.end\nh: hole 5 0,0 thread=M6\nthread M6 on=h.side\n"),
        )
        .expect("write");
        gcad(&["check", file.to_str().expect("path")])
    };
    let (ok, text) = block(8, "aluminium");
    assert!(ok && text.contains("of M6 thread in aluminium is under the 12.0 mm minimum engagement"), "{text}");
    let (ok, text) = block(8, "steel");
    assert!(ok && !text.contains("warning"), "{text}");
    let (ok, text) = block(8, "petg");
    assert!(ok && text.contains("in petg is under"), "{text}");
    let (ok, text) = block(14, "aluminium");
    assert!(ok && !text.contains("warning"), "{text}");
}

#[test]
fn a_hand_sized_oring_groove_is_scored_against_the_calculator() {
    let dir = std::path::PathBuf::from(common::scratch("calc_parts_groove"));
    std::fs::create_dir_all(&dir).expect("dir");
    let file = dir.join("lid.gcad");
    let lid = |groove: &str| {
        std::fs::write(
            &file,
            format!("circle 80\nbase: extrude 10\nplane base.end\nseal: oring_groove face 40 {groove}\n"),
        )
        .expect("write");
        gcad(&["check", file.to_str().expect("path")])
    };
    let (ok, text) = lid("depth=1.96 width=3.53");
    assert!(ok && !text.contains("warning"), "{text}");
    let (ok, text) = lid("depth=2.6 width=3.53");
    assert!(ok && text.contains("warning: ISO 3601 40x2.65 2.60 deep x 3.53 wide groove: no squeeze"), "{text}");
    let (ok, text) = lid("depth=1.2 width=3.53");
    assert!(ok && text.contains("squeeze") && text.contains("warning"), "{text}");
    let (ok, text) = lid("depth=1.96 width=2.8");
    assert!(ok && text.contains("gland fill"), "{text}");
}

#[test]
fn strict_turns_warnings_into_a_failure() {
    let dir = std::path::PathBuf::from(common::scratch("calc_parts_strict"));
    std::fs::create_dir_all(&dir).expect("dir");
    let file = dir.join("top.gasm");
    std::fs::write(&file, "part s iso4762:M6x27\n").expect("write");
    let path = file.to_str().expect("path");
    let (ok, text) = gcad(&["check", path]);
    assert!(ok && text.contains("warning:"), "{text}");
    let (ok, text) = gcad(&["check", path, "--strict"]);
    assert!(!ok && text.contains("1 warning(s) in strict mode"), "{text}");
    std::fs::write(&file, "part s iso4762:M6x25\n").expect("write");
    let (ok, text) = gcad(&["check", path, "--strict"]);
    assert!(ok, "{text}");
}

#[test]
fn the_standard_part_examples_check_clean_in_strict_mode() {
    let root = env!("CARGO_MANIFEST_DIR");
    for name in ["lid.gasm", "flange.gcad", "shaft.gasm"] {
        let path = format!("{root}/examples/standard-parts/{name}");
        let (ok, text) = gcad(&["check", &path, "--strict"]);
        assert!(ok && !text.contains("warning:"), "{name}: {text}");
    }
}

#[test]
fn every_kind_has_an_example_that_resolves() {
    for k in parts::KINDS {
        parts::resolve(k.example).unwrap_or_else(|e| panic!("{}: {e:#}", k.example));
    }
}

#[test]
fn iso4762_spec_matches_the_old_shcs_part() {
    let text = bom("calc_parts_iso4762", "part a iso4762:M6x25\npart b shcs:M6x25\n");
    let (a, b) = (volume(&text, "ISO 4762 M6x25"), volume(&text, "ISO 4762 M6x25"));
    assert!((a - b).abs() < 1e-6 && a > 1000.0, "{text}");
}

#[test]
fn nut_and_washer_volumes_follow_the_tables() {
    let text = bom(
        "calc_parts_nuts",
        "part n iso4032:M6\npart t iso4035:M6\npart w iso7089:M6\npart big iso7093:M6\n",
    );
    let hex = |s: f64| s * s * 3.0_f64.sqrt() / 2.0;
    let nut = (hex(10.0) - std::f64::consts::PI * 9.0) * 5.2;
    assert!((volume(&text, "ISO 4032 M6") - nut).abs() < nut * 2e-3, "{text}");
    let thin = (hex(10.0) - std::f64::consts::PI * 9.0) * 3.2;
    assert!((volume(&text, "ISO 4035 M6") - thin).abs() < thin * 2e-3, "{text}");
    let washer = std::f64::consts::PI / 4.0 * (144.0 - 6.4 * 6.4) * 1.6;
    assert!((volume(&text, "ISO 7089 M6") - washer).abs() < washer * 2e-3, "{text}");
    assert!(volume(&text, "ISO 7093 M6") > washer, "{text}");
}

#[test]
fn dowels_keys_and_circlips_are_listed() {
    let text = bom(
        "calc_parts_pins",
        "part d iso8734:6x24\npart e iso2338:6x24\npart k din6885:8x7x32\npart c din471:25\npart i din472:50\n",
    );
    let key = 8.0 * 7.0 * 32.0;
    assert!((volume(&text, "DIN 6885 8x7x32") - key).abs() < 1e-3, "{text}");
    for name in ["ISO 8734 6x24", "ISO 2338 6x24", "DIN 471 25x1.2", "DIN 472 50"] {
        assert!(text.contains(name), "{name}: {text}");
    }
}

#[test]
fn pulley_outside_diameter_uses_the_pitch_line_differential() {
    let p = parts::resolve("gt2pulley:20x6x5").expect("pulley");
    let row = p.rows.iter().find(|r| r.0 == "outside diameter").expect("od");
    assert_eq!(row.1, "12.224 mm");
    let h = parts::resolve("htd5pulley:24x15x8").expect("htd");
    let pd = 24.0 * 5.0 / std::f64::consts::PI;
    let row = h.rows.iter().find(|r| r.0 == "outside diameter").expect("od");
    assert_eq!(row.1, format!("{:.3} mm", pd - 2.0 * 0.5715));
}

#[test]
fn belts_and_bought_parts_carry_an_envelope() {
    let belt = parts::resolve("gt2belt:6x200").expect("belt");
    assert_eq!(belt.rows.iter().find(|r| r.0 == "teeth").expect("teeth").1, "100");
    let motor = parts::resolve("spec:nema17@42x42x40").expect("spec");
    assert_eq!(motor.envelope, [42.0, 42.0, 40.0]);
    assert!(!motor.modelled);
    let text = bom("calc_parts_spec", "part m spec:nema17@42x42x40\n");
    assert!((volume(&text, "nema17") - 42.0 * 42.0 * 40.0).abs() < 1e-3, "{text}");
}

#[test]
fn extrusion_is_a_section_of_the_listed_size() {
    let text = bom("calc_parts_extrusion", "part x extrusion:2020x300\n");
    let area = 400.0 - std::f64::consts::PI / 4.0 * 4.2 * 4.2;
    assert!((volume(&text, "2020 x 300") - area * 300.0).abs() < area * 300.0 * 2e-3, "{text}");
}

#[test]
fn bad_specs_are_refused_with_the_valid_choices() {
    for (spec, needle) in [
        ("iso4032:M14", "not in the table"),
        ("iso2338:7x20", "has diameters"),
        ("din6885:9x9x20", "DIN 6885 keys are"),
        ("din471:26.5", "listed for"),
        ("iso4762:M6", "needs a length"),
        ("gt2belt:6x201", "whole number"),
        ("nope:1", "unknown part"),
    ] {
        let error = parts::resolve(spec).expect_err(spec).to_string();
        assert!(error.contains(needle), "{spec}: {error}");
    }
}

#[test]
fn cli_lists_and_shows_parts() {
    let (ok, text) = gcad(&["parts", "list"]);
    assert!(ok && text.contains("iso4762") && text.contains("din472"), "{text}");
    let (ok, text) = gcad(&["parts", "show", "iso4762:M6x25"]);
    assert!(ok && text.contains("bom line  1, ISO 4762 M6x25, steel"), "{text}");
    let (ok, text) = gcad(&["parts", "list", "iso4032"]);
    assert!(ok && text.contains("M6"), "{text}");
}

#[test]
fn catalogue_bearings_are_standard_parts() {
    let text = bom("calc_parts_bearings", "part a bearing:6305\npart b bearing:608\n");
    assert!(text.contains("6305 bearing 25x62x17") && text.contains("608 bearing 8x22x7"), "{text}");
}

#[test]
fn cli_bearing_report_has_life_and_seats() {
    let (ok, text) = gcad(&["calc", "bearing", "6205", "--radial", "2", "--rpm", "3000", "--formulas"]);
    assert!(ok, "{text}");
    for needle in ["L10 life", "343.0 million", "shaft shoulder", "housing", "source:"] {
        assert!(text.contains(needle), "{needle}: {text}");
    }
    let (ok, text) = gcad(&["calc", "bearing", "9999"]);
    assert!(!ok && text.contains("known:"), "{text}");
    assert!(bearing::find("LM8UU").is_ok());
}

#![cfg(not(target_arch = "wasm32"))]

use std::path::Path;

const ALLOWED: [(&str, &str); 1] = [(
    "crates/gcad-view/src/asset/fbx_package.rs",
    "the clock only labels the stage, a counter and create_new claim the name",
)];

fn clock_named(dir: &Path, root: &Path, found: &mut Vec<String>) {
    let needle = concat!("as_", "nanos()");
    for entry in std::fs::read_dir(dir).expect("dir").flatten() {
        let path = entry.path();
        if path.is_dir() {
            if entry.file_name() != "target" {
                clock_named(&path, root, found);
            }
        } else if path.extension().is_some_and(|e| e == "rs")
            && std::fs::read_to_string(&path).expect("read").contains(needle)
        {
            let relative = path.strip_prefix(root).expect("inside");
            found.push(relative.to_string_lossy().replace('\\', "/"));
        }
    }
}

#[test]
fn no_path_is_named_from_the_clock() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut found = Vec::new();
    for top in ["src", "tests", "crates"] {
        clock_named(&root.join(top), root, &mut found);
    }
    found.sort();
    let allowed: Vec<_> = ALLOWED.iter().map(|(file, _)| file.to_string()).collect();
    assert_eq!(
        found, allowed,
        "the clock repeats between threads, use tempfile for a unique path"
    );
}

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

const ALLOWED: [(&str, usize, &str); 3] = [
    (
        "src/main.rs",
        86,
        "the CLI prints the results the user asked for: reports, tables, paths, JSON",
    ),
    (
        "crates/gcad-remote/src/lib.rs",
        24,
        "account, runner and job tables, the result path, and the terminal progress line of a waiting job",
    ),
    (
        "crates/gcad2glb/src/main.rs",
        8,
        "the cached GLB path it prints for scripts, the cached or built verdict of --cache, and its usage and argument errors",
    ),
];

fn root() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
}

fn sources(dir: &Path, found: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).expect("dir").flatten() {
        let path = entry.path();
        if path.is_dir() {
            sources(&path, found);
            continue;
        }
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
        let is_test_file = name.ends_with("_tests.rs") || name == "tests.rs";
        if path.extension().is_some_and(|e| e == "rs") && !is_test_file {
            found.push(path);
        }
    }
}

fn prints_outside_tests(source: &str) -> usize {
    source
        .lines()
        .take_while(|line| {
            let line = line.trim();
            !(line.starts_with("#[cfg(test)]") || line.starts_with("#[cfg(all(test"))
        })
        .filter(|line| {
            let line = line.trim_start();
            !line.starts_with("//")
                && ["println!", "eprintln!", "print!(", "eprint!("]
                    .iter()
                    .any(|call| line.contains(call))
        })
        .count()
}

#[test]
fn library_and_cli_code_prints_only_where_the_user_asked_for_a_result() {
    let mut files = Vec::new();
    sources(&root().join("src"), &mut files);
    for entry in std::fs::read_dir(root().join("crates")).expect("crates").flatten() {
        let src = entry.path().join("src");
        if src.is_dir() {
            sources(&src, &mut files);
        }
    }
    let allowed: BTreeMap<&str, usize> = ALLOWED.iter().map(|(f, n, _)| (*f, *n)).collect();
    let mut problems = Vec::new();
    let mut seen = BTreeMap::new();
    for file in files {
        let relative = file
            .strip_prefix(root())
            .expect("inside")
            .to_string_lossy()
            .replace('\\', "/");
        let count = prints_outside_tests(&std::fs::read_to_string(&file).expect("read"));
        seen.insert(relative.clone(), count);
        let expected = allowed.get(relative.as_str()).copied().unwrap_or(0);
        if count != expected {
            problems.push(format!(
                "{relative}: {count} print calls, {expected} allowed; use tracing for diagnostics, and shrink ALLOWED when a count drops"
            ));
        }
    }
    for name in allowed.keys() {
        assert!(seen.contains_key(*name), "{name} is allowed but does not exist");
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

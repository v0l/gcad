use std::path::{Path, PathBuf};

pub(crate) fn temp(prefix: &str) -> PathBuf {
    within(&std::env::temp_dir(), prefix)
}

pub(crate) fn repo(prefix: &str) -> PathBuf {
    let target = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target");
    std::fs::create_dir_all(&target).unwrap();
    within(&target, prefix)
}

fn within(parent: &Path, prefix: &str) -> PathBuf {
    tempfile::Builder::new()
        .prefix(prefix)
        .tempdir_in(parent)
        .unwrap()
        .keep()
}

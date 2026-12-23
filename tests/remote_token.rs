use gcad::remote;
use std::path::{Path, PathBuf};

const CANARY: &str = "CANARY-token-5d21f0-secret";

static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[test]
fn the_linux_build_needs_no_system_library_a_plain_runner_lacks() {
    let tree = std::process::Command::new(env!("CARGO"))
        .args([
            "tree",
            "--locked",
            "--offline",
            "--workspace",
            "--prefix=none",
        ])
        .args([
            "--edges=normal,build,dev",
            "--target=x86_64-unknown-linux-gnu",
        ])
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .output()
        .expect("cargo tree");
    let listed = String::from_utf8_lossy(&tree.stdout);
    assert!(listed.contains("keyring "), "{listed}");
    assert!(!listed.contains("libdbus-sys "), "libdbus is linked again");
}

fn sandbox(name: &str) -> (PathBuf, std::sync::MutexGuard<'static, ()>) {
    let guard = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let dir = std::env::temp_dir().join(format!("gcad-token-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("sandbox");
    unsafe {
        std::env::set_var("XDG_CONFIG_HOME", &dir);
        std::env::remove_var("GCAD_SIMS_TOKEN");
        std::env::remove_var("GCAD_NO_KEYRING");
        std::env::set_var("GCAD_SIMS_SERVER", "http://127.0.0.1:9");
    }
    remote::use_memory_store();
    (dir, guard)
}

fn files_under(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for entry in std::fs::read_dir(dir).expect("dir").flatten() {
        let path = entry.path();
        if path.is_dir() {
            out.extend(files_under(&path));
        } else {
            out.push(path);
        }
    }
    out
}

fn config_file(dir: &Path) -> PathBuf {
    dir.join("gcad").join("remote.toml")
}

fn leaked(dir: &Path) -> bool {
    files_under(dir).iter().any(|f| {
        std::fs::read(f)
            .map(|b| b.windows(CANARY.len()).any(|w| w == CANARY.as_bytes()))
            .unwrap_or(false)
    })
}

#[test]
fn the_token_after_login_is_in_the_credential_store_and_in_no_file() {
    let (dir, _guard) = sandbox("login");
    let _ = remote::login(CANARY, None);
    assert!(!leaked(&dir), "the token was written to a file");
    assert!(remote::has_account());
    assert!(
        std::fs::read_to_string(config_file(&dir))
            .expect("config")
            .contains("server")
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_plain_text_token_in_an_old_file_is_moved_once_and_removed() {
    let (dir, _guard) = sandbox("migrate");
    std::fs::create_dir_all(dir.join("gcad")).expect("dir");
    std::fs::write(
        config_file(&dir),
        format!("server = \"http://127.0.0.1:9\"\ntoken = \"{CANARY}\"\n"),
    )
    .expect("old file");
    assert!(leaked(&dir));
    assert!(remote::has_account());
    assert!(!leaked(&dir), "the old file entry was not removed");
    let text = std::fs::read_to_string(config_file(&dir)).expect("config");
    assert!(text.contains("server") && !text.contains("token"), "{text}");
    assert!(remote::has_account(), "the token must still be read back");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn with_no_credential_store_login_fails_clearly_and_writes_nothing_in_plain_text() {
    let (dir, _guard) = sandbox("headless");
    unsafe { std::env::set_var("GCAD_NO_KEYRING", "1") };
    let error = remote::login(CANARY, None).expect_err("no store");
    let message = format!("{error:#}");
    assert!(
        message.contains("credential store is not available") && message.contains("GCAD_SIMS_TOKEN"),
        "{message}"
    );
    assert!(!message.contains(CANARY));
    assert!(!leaked(&dir), "the token reached a file");
    assert!(!remote::has_account());
    unsafe { std::env::remove_var("GCAD_NO_KEYRING") };
    let _ = std::fs::remove_dir_all(&dir);
}

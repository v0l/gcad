#[path = "common/sandbox.rs"]
mod sandbox;

use sandbox::sandboxed;

#[test]
fn a_panic_writes_its_cause_and_a_backtrace_to_the_log() {
    let dir = std::env::temp_dir().join(format!("gcad-panic-log-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let output = sandboxed(env!("CARGO_BIN_EXE_gcad"))
        .args(["panic-probe", "the cause of the crash"])
        .env("GCAD_DATA_DIR", &dir)
        .output()
        .expect("run gcad");
    assert!(!output.status.success());
    let text = std::fs::read_to_string(dir.join("logs").join("gcad.log")).expect("log");
    let _ = std::fs::remove_dir_all(&dir);
    assert!(text.contains("panic at src/main.rs:"), "{text}");
    assert!(text.contains("the cause of the crash"), "{text}");
    assert!(text.contains(" 0: "), "{text}");
}

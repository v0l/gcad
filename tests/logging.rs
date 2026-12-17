use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const CANARY: &str = "CANARY-7f3a9c-secret";

fn sandbox(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("gcad-logging-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("sandbox");
    dir
}

fn gcad(sandbox: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_gcad"))
        .args(args)
        .env("GCAD_CONFIG_DIR", sandbox.join("config"))
        .env("GCAD_DATA_DIR", sandbox.join("data"))
        .env("GCAD_NO_PART_CACHE", "1")
        .env_remove("GCAD_LOG")
        .env_remove("RUST_LOG")
        .env("GCAD_SIMS_TOKEN", CANARY)
        .env("GCAD_NO_KEYRING", "1")
        .output()
        .expect("gcad runs")
}

fn text(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn part(sandbox: &Path) -> String {
    let path = sandbox.join("plate.gcad");
    std::fs::write(&path, "rect 20 10\nextrude 3\n").expect("part");
    path.to_string_lossy().into_owned()
}

#[test]
fn a_real_run_leaves_a_startup_block_and_a_timed_operation_in_the_log_file() {
    let dir = sandbox("real");
    let file = part(&dir);
    assert!(gcad(&dir, &["check", &file]).status.success());
    let path = text(&gcad(&dir, &["log", "path"]));
    let log = std::fs::read_to_string(path.trim()).expect("log file");
    assert!(log.contains("startup"), "{log}");
    assert!(log.contains("version="), "{log}");
    assert!(log.contains("pid="), "{log}");
    assert!(log.contains("start operation=check"), "{log}");
    assert!(log.contains("end operation=check seconds="), "{log}");
    let tail = text(&gcad(&dir, &["log", "tail", "-n", "2"]));
    assert_eq!(tail.lines().count(), 2);
    let exported = dir.join("export.log");
    assert!(
        gcad(&dir, &["log", "export", exported.to_str().expect("utf8")])
            .status
            .success()
    );
    assert!(std::fs::read_to_string(exported).expect("export").contains("startup"));
}

#[test]
fn a_failing_command_logs_its_cause_chain_before_the_error_is_shown() {
    let dir = sandbox("failure");
    let missing = dir.join("missing.gcad");
    let run = gcad(&dir, &["check", missing.to_str().expect("utf8")]);
    assert!(!run.status.success());
    let path = text(&gcad(&dir, &["log", "path"]));
    let log = std::fs::read_to_string(path.trim()).expect("log file");
    assert!(log.contains("ERROR"), "{log}");
    assert!(log.contains("operation=check"), "{log}");
}

#[test]
fn a_level_written_by_one_process_is_read_by_the_next() {
    let dir = sandbox("level");
    assert_eq!(text(&gcad(&dir, &["log", "level"])).trim(), "info");
    assert!(gcad(&dir, &["log", "level", "debug"]).status.success());
    assert_eq!(text(&gcad(&dir, &["log", "level"])).trim(), "debug");
    assert_eq!(
        text(&gcad(&dir, &["config", "get", "log.level"])).trim(),
        "debug"
    );
    let bad = gcad(&dir, &["log", "level", "loud"]);
    assert!(!bad.status.success());
    let file = part(&dir);
    assert!(gcad(&dir, &["check", &file]).status.success());
    let path = text(&gcad(&dir, &["log", "path"]));
    let log = std::fs::read_to_string(path.trim()).expect("log file");
    assert!(log.contains("level=\"debug\"") || log.contains("level=debug"), "{log}");
}

#[test]
fn config_set_get_export_import_round_trip_through_the_store() {
    let dir = sandbox("config");
    assert!(gcad(&dir, &["config", "set", "units", "inch"]).status.success());
    assert_eq!(text(&gcad(&dir, &["config", "get", "units"])).trim(), "inch");
    let exported = text(&gcad(&dir, &["config", "export"]));
    let file = dir.join("seed.toml");
    std::fs::write(&file, exported).expect("seed");
    let other = sandbox("config-other");
    let imported = gcad(&other, &["config", "import", file.to_str().expect("utf8")]);
    assert!(imported.status.success());
    assert_eq!(text(&gcad(&other, &["config", "get", "units"])).trim(), "inch");
}

#[test]
fn a_secret_never_reaches_the_log_the_console_or_the_config_output() {
    let dir = sandbox("canary");
    let secret_part = dir.join("secret.gcad");
    std::fs::write(&secret_part, format!("rect 20 10\nextrude 3\n// {CANARY}\n")).expect("part");
    assert!(gcad(&dir, &["config", "set", "remote.token", CANARY]).status.success());
    let mut everything = String::new();
    for args in [
        vec!["check", secret_part.to_str().expect("utf8")],
        vec!["config", "list"],
        vec!["config", "get", "remote.token"],
        vec!["config", "export"],
        vec!["config", "path"],
        vec!["log", "tail", "-n", "200"],
    ] {
        let run = gcad(&dir, &args);
        everything.push_str(&String::from_utf8_lossy(&run.stdout));
        everything.push_str(&String::from_utf8_lossy(&run.stderr));
    }
    let path = text(&gcad(&dir, &["log", "path"]));
    everything.push_str(&std::fs::read_to_string(path.trim()).expect("log file"));
    assert!(!everything.contains(CANARY), "the canary leaked");
}

#[test]
fn unknown_arguments_print_usage_and_never_start_the_viewer() {
    let dir = sandbox("usage");
    for args in [vec!["--bogus"], vec!["log", "nonsense"], vec!["config", "set"]] {
        let run = gcad(&dir, &args);
        assert_eq!(run.status.code(), Some(2), "{args:?}");
        assert!(String::from_utf8_lossy(&run.stderr).contains("Usage"), "{args:?}");
    }
}

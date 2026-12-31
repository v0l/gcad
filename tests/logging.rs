#[path = "common/sandbox.rs"]
mod sandbox;

use sandbox::sandboxed;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::time::{Duration, Instant};

const CANARY: &str = "CANARY-7f3a9c-secret";

fn sandbox(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("gcad-logging-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("sandbox");
    dir
}

fn gcad(sandbox: &Path, args: &[&str]) -> Output {
    gcad_command(sandbox, args).output().expect("gcad runs")
}

fn gcad_command(sandbox: &Path, args: &[&str]) -> Command {
    let mut command = sandboxed(env!("CARGO_BIN_EXE_gcad"));
    command
        .args(args)
        .env("GCAD_CONFIG_DIR", sandbox.join("config"))
        .env("GCAD_DATA_DIR", sandbox.join("data"))
        .env("GCAD_NO_PART_CACHE", "1")
        .env_remove("GCAD_LOG")
        .env_remove("RUST_LOG")
        .env("GCAD_SIMS_TOKEN", CANARY)
        .env("GCAD_NO_KEYRING", "1");
    command
}

fn all_finish(commands: Vec<Command>, limit: Duration) -> Vec<Output> {
    let deadline = Instant::now() + limit;
    let mut children: Vec<_> = commands
        .into_iter()
        .map(|mut command| {
            command
                .stdout(Stdio::null())
                .stderr(Stdio::piped())
                .spawn()
                .expect("gcad starts")
        })
        .collect();
    let mut hung = 0;
    for child in &mut children {
        while child.try_wait().expect("status").is_none() {
            if Instant::now() > deadline {
                child.kill().expect("kill");
                child.wait().expect("reaped");
                hung += 1;
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }
    assert_eq!(hung, 0, "processes still running after {limit:?}");
    children
        .into_iter()
        .map(|child| child.wait_with_output().expect("output"))
        .collect()
}

fn log_files(sandbox: &Path) -> Vec<String> {
    std::fs::read_dir(sandbox.join("data").join("logs"))
        .expect("log directory")
        .map(|entry| entry.expect("entry").path())
        .filter(|path| path.is_file())
        .map(|path| std::fs::read_to_string(path).expect("log file"))
        .collect()
}

#[test]
fn processes_rotating_one_log_at_once_all_finish_and_lose_no_line() {
    let dir = sandbox("processes");
    let file = part(&dir);
    assert!(gcad(&dir, &["config", "set", "log.rotate_lines", "5"]).status.success());
    assert!(gcad(&dir, &["config", "set", "log.keep", "1000"]).status.success());
    assert!(gcad(&dir, &["check", &file]).status.success());
    let (rounds, writers) = (20, 8);
    for _ in 0..rounds {
        let mut commands: Vec<_> =
            (0..writers).map(|_| gcad_command(&dir, &["check", &file])).collect();
        commands.push(gcad_command(&dir, &["log", "tail"]));
        for output in all_finish(commands, Duration::from_secs(60)) {
            let stderr = String::from_utf8_lossy(&output.stderr);
            assert!(output.status.success() && !stderr.contains("panicked"), "{stderr}");
        }
    }
    let files = log_files(&dir);
    assert!(files.len() > rounds, "only {} files", files.len());
    let log = files.concat();
    assert!(!log.contains("panic at"), "{log}");
    let runs = rounds * writers + 1;
    assert_eq!(log.matches("start operation=check").count(), runs);
    assert_eq!(log.matches("end operation=check").count(), runs);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_panic_inside_a_log_write_is_logged_once_and_the_process_still_exits() {
    let dir = sandbox("panic-in-write");
    let file = part(&dir);
    assert!(gcad(&dir, &["config", "set", "log.rotate_lines", "1"]).status.success());
    let logs = dir.join("data").join("logs");
    std::fs::create_dir_all(logs.join("gcad.log.1")).expect("obstacle");
    std::fs::write(logs.join("gcad.log"), "an old line\n".repeat(100)).expect("full log");
    let outputs = all_finish(
        vec![gcad_command(&dir, &["check", &file])],
        Duration::from_secs(60),
    );
    assert!(outputs[0].status.success(), "{:?}", outputs[0]);
    let log = log_files(&dir).concat();
    assert_eq!(log.matches("panic at").count(), 1, "{log}");
    assert!(log.contains("startup"), "{log}");
    assert!(log.contains("end operation=check"), "{log}");
    let _ = std::fs::remove_dir_all(&dir);
}

fn spawns(dir: &Path, found: &mut Vec<String>) {
    for entry in std::fs::read_dir(dir).expect("dir").flatten() {
        let path = entry.path();
        if path.is_dir() {
            spawns(&path, found);
        } else if path.extension().is_some_and(|e| e == "rs") {
            let source = std::fs::read_to_string(&path).expect("read");
            let needle = concat!("Command::", "new(");
            for program in source.split(needle).skip(1) {
                let program = program.trim_start().lines().next().unwrap_or("");
                found.push(format!("{}: {program}", path.display()));
            }
        }
    }
}

#[test]
fn every_test_that_runs_gcad_uses_a_sandbox_data_directory() {
    const NOT_GCAD: [&str; 8] = [
        "env!(\"CARGO\")",
        "std::env::var(\"CARGO\")",
        "\"git\"",
        "\"cc\"",
        "&python",
        "python)",
        "&exe).arg(example)",
        "program);",
    ];
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut found = Vec::new();
    spawns(&root.join("tests"), &mut found);
    for entry in std::fs::read_dir(root.join("crates")).expect("crates").flatten() {
        let tests = entry.path().join("tests");
        if tests.is_dir() {
            spawns(&tests, &mut found);
        }
    }
    assert!(!found.is_empty());
    found.retain(|f| {
        let (_, program) = f.split_once(".rs: ").expect("path");
        !NOT_GCAD.iter().any(|allowed| program.starts_with(allowed))
    });
    assert!(
        found.is_empty(),
        "use sandboxed() from tests/common/sandbox.rs:\n{}",
        found.join("\n")
    );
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

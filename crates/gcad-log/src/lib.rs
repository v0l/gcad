use anyhow::{Context, Result, bail};
use file_rotate::compression::Compression;
use file_rotate::suffix::AppendCount;
use file_rotate::{ContentLimit, FileRotate};
use gcad_host::store::{Store, data_dir, is_secret};
use std::fs::{File, OpenOptions, TryLockError};
use std::io::{BufRead, Write};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;
use tracing_subscriber::EnvFilter;
use tracing_subscriber::Layer;
use tracing_subscriber::layer::SubscriberExt;
use tracing_subscriber::util::SubscriberInitExt;

pub const LEVEL_KEY: &str = "log.level";
pub const ROTATE_LINES_KEY: &str = "log.rotate_lines";
pub const KEEP_KEY: &str = "log.keep";
pub const DEFAULT_LEVEL: &str = "info";
pub const LEVELS: [&str; 6] = ["off", "error", "warn", "info", "debug", "trace"];
pub const MEASURED_LINE_BYTES: u64 = 160;
pub const DEFAULT_ROTATE_LINES: u64 = 20_000;
pub const DEFAULT_KEEP: usize = 5;
const QUIET: &str = "wgpu=warn,naga=warn,winit=warn,eframe=warn,egui=warn,ureq=warn,rustls=warn";
const FILE_NAME: &str = "gcad.log";
const LOCK_NAME: &str = "gcad.log.lock";

pub fn default_rotate_bytes() -> u64 {
    MEASURED_LINE_BYTES * DEFAULT_ROTATE_LINES
}

pub fn log_dir() -> Option<PathBuf> {
    data_dir().map(|d| d.join("logs"))
}

pub fn log_path() -> Option<PathBuf> {
    log_dir().map(|d| d.join(FILE_NAME))
}

pub fn file_directive(level: &str) -> String {
    format!("{level},{QUIET}")
}

pub fn file_level(store: Option<&Store>) -> String {
    std::env::var("GCAD_LOG")
        .ok()
        .filter(|v| valid_level(v))
        .or_else(|| store.and_then(|s| s.get(LEVEL_KEY)).filter(|v| valid_level(v)))
        .unwrap_or_else(|| DEFAULT_LEVEL.to_string())
}

pub fn valid_level(level: &str) -> bool {
    LEVELS.contains(&level)
}

pub fn rotate_bytes(store: Option<&Store>) -> u64 {
    store
        .and_then(|s| s.get(ROTATE_LINES_KEY))
        .and_then(|v| v.parse::<u64>().ok())
        .filter(|n| *n > 0)
        .map(|lines| lines * MEASURED_LINE_BYTES)
        .unwrap_or_else(default_rotate_bytes)
}

pub fn keep(store: Option<&Store>) -> usize {
    store
        .and_then(|s| s.get(KEEP_KEY))
        .and_then(|v| v.parse::<usize>().ok())
        .filter(|n| *n > 0)
        .unwrap_or(DEFAULT_KEEP)
}

pub struct Writer {
    dir: PathBuf,
    bytes: u64,
    keep: usize,
    rotation_failed: AtomicBool,
}

fn open_lock(dir: &Path) -> std::io::Result<File> {
    OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(dir.join(LOCK_NAME))
}

impl Writer {
    fn append(&self) -> std::io::Result<File> {
        OpenOptions::new()
            .create(true)
            .append(true)
            .open(self.dir.join(FILE_NAME))
    }

    fn is_full(&self, extra: usize) -> bool {
        std::fs::metadata(self.dir.join(FILE_NAME))
            .is_ok_and(|m| m.len() > 0 && m.len() + extra as u64 > self.bytes)
    }

    fn rotate(&self) -> std::io::Result<()> {
        FileRotate::new(
            self.dir.join(FILE_NAME),
            AppendCount::new(self.keep),
            ContentLimit::None,
            Compression::None,
            None,
        )
        .rotate()
    }

    fn rotate_if_full(&self, extra: usize) {
        if self.rotation_failed.load(Ordering::Relaxed) || !self.is_full(extra) {
            return;
        }
        let lock = match open_lock(&self.dir).map(|lock| (lock.try_lock(), lock)) {
            Ok((Ok(()), lock)) => lock,
            Ok((Err(TryLockError::WouldBlock), _)) => return,
            Ok((Err(TryLockError::Error(error)), _)) | Err(error) => {
                return self.stop_rotating(&error);
            }
        };
        if self.is_full(extra) {
            match catch_unwind(AssertUnwindSafe(|| self.rotate())) {
                Ok(Ok(())) => {}
                Ok(Err(error)) => self.stop_rotating(&error),
                Err(_) => self.rotation_failed.store(true, Ordering::Relaxed),
            }
        }
        drop(lock);
    }

    fn stop_rotating(&self, error: &std::io::Error) {
        if !self.rotation_failed.swap(true, Ordering::Relaxed) {
            tracing::error!(dir = %self.dir.display(), "log rotation failed: {error}");
        }
    }
}

pub struct Handle<'a>(&'a Writer);

impl Write for Handle<'_> {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0.rotate_if_full(buf.len());
        self.0.append()?.write_all(buf)?;
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl<'a> tracing_subscriber::fmt::MakeWriter<'a> for Writer {
    type Writer = Handle<'a>;

    fn make_writer(&'a self) -> Handle<'a> {
        Handle(self)
    }
}

pub fn open_file(dir: &Path, bytes: u64, keep: usize) -> std::io::Result<Writer> {
    std::fs::create_dir_all(dir)?;
    let writer = Writer {
        dir: dir.to_path_buf(),
        bytes,
        keep,
        rotation_failed: AtomicBool::new(false),
    };
    writer.append()?;
    Ok(writer)
}

pub struct Session {
    pub path: Option<PathBuf>,
}

pub fn init(app: &str) -> Session {
    let store = Store::open();
    let level = file_level(store.as_ref());
    let console = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("warn"));
    let file_filter = EnvFilter::try_new(file_directive(&level))
        .unwrap_or_else(|_| EnvFilter::new(file_directive(DEFAULT_LEVEL)));
    let console_layer = tracing_subscriber::fmt::layer()
        .with_writer(std::io::stderr)
        .with_target(false)
        .with_filter(console);
    let file = log_dir().and_then(|dir| {
        open_file(&dir, rotate_bytes(store.as_ref()), keep(store.as_ref())).ok()
    });
    let path = file.as_ref().and(log_path());
    let file_layer = file.map(|f| {
        tracing_subscriber::fmt::layer()
            .with_writer(f)
            .with_ansi(false)
            .with_filter(file_filter)
    });
    let _ = tracing_subscriber::registry()
        .with(console_layer)
        .with(file_layer)
        .try_init();
    install_panic_hook();
    startup_block(app, &level, store.as_ref(), path.as_deref());
    Session { path }
}

pub fn panic_line(message: &str, place: &str, backtrace: &str) -> String {
    format!("panic at {place}: {message}\n{backtrace}")
}

pub fn install_panic_hook() {
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let backtrace = std::backtrace::Backtrace::force_capture();
        let place = info
            .location()
            .map(|l| format!("{}:{}", l.file(), l.line()))
            .unwrap_or_default();
        let message = info
            .payload()
            .downcast_ref::<&str>()
            .map(|s| s.to_string())
            .or_else(|| info.payload().downcast_ref::<String>().cloned())
            .unwrap_or_default();
        tracing::error!("{}", panic_line(&message, &place, &backtrace.to_string()));
        previous(info);
    }));
}

pub fn redacted_settings(store: &Store) -> Vec<(String, String)> {
    store
        .list()
        .into_iter()
        .map(|(name, value)| {
            if is_secret(&name) {
                (name, "<redacted>".to_string())
            } else {
                (name, value)
            }
        })
        .collect()
}

fn startup_block(app: &str, level: &str, store: Option<&Store>, path: Option<&Path>) {
    let settings = store
        .map(|s| {
            redacted_settings(s)
                .into_iter()
                .map(|(n, v)| format!("{n}={v}"))
                .collect::<Vec<_>>()
                .join(" ")
        })
        .unwrap_or_default();
    tracing::info!(
        app,
        version = gcad_version::BUILD,
        os = std::env::consts::OS,
        arch = std::env::consts::ARCH,
        pid = std::process::id(),
        cwd = ?std::env::current_dir().ok(),
        log = ?path,
        level,
        config = ?store.map(Store::path),
        settings,
        cpus = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(0),
        "startup"
    );
}

pub fn command_name(mut args: impl Iterator<Item = String>) -> String {
    args.find(|a| !a.starts_with('-'))
        .unwrap_or_else(|| "view".to_string())
}

pub struct Operation {
    name: String,
    started: Instant,
}

pub fn begin(name: impl Into<String>) -> Operation {
    let name = name.into();
    tracing::info!(operation = %name, "start");
    Operation {
        name,
        started: Instant::now(),
    }
}

impl Operation {
    pub fn finish<T>(self, result: &Result<T>) {
        let seconds = self.started.elapsed().as_secs_f64();
        match result {
            Ok(_) => tracing::info!(operation = %self.name, seconds, "end"),
            Err(error) => {
                tracing::error!(operation = %self.name, seconds, step = %self.name, "failed: {error:#}")
            }
        }
    }
}

pub fn timed<T>(name: &str, f: impl FnOnce() -> Result<T>) -> Result<T> {
    let operation = begin(name);
    let result = f();
    operation.finish(&result);
    result
}

fn current_files() -> Result<Vec<PathBuf>> {
    let dir = log_dir().context("there is no data directory for the log")?;
    let mut files: Vec<(u32, PathBuf)> = Vec::new();
    for entry in std::fs::read_dir(&dir).with_context(|| format!("reading {}", dir.display()))? {
        let path = entry?.path();
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
        if name == FILE_NAME {
            files.push((0, path));
        } else if let Some(n) = name
            .strip_prefix(&format!("{FILE_NAME}."))
            .and_then(|n| n.parse::<u32>().ok())
        {
            files.push((n, path));
        }
    }
    files.sort_by_key(|f| std::cmp::Reverse(f.0));
    Ok(files.into_iter().map(|(_, p)| p).collect())
}

pub fn lines() -> Result<Vec<String>> {
    let lock = log_dir().and_then(|dir| open_lock(&dir).ok());
    let _held = lock.as_ref().map(File::lock_shared);
    let mut out = Vec::new();
    for path in current_files()? {
        let file = std::fs::File::open(&path)?;
        for line in std::io::BufReader::new(file).lines() {
            out.push(line?);
        }
    }
    Ok(out)
}

pub fn tail(count: usize) -> Result<Vec<String>> {
    let all = lines()?;
    let from = all.len().saturating_sub(count);
    Ok(all[from..].to_vec())
}

pub fn export(destination: &Path) -> Result<usize> {
    let all = lines()?;
    let mut text = all.join("\n");
    text.push('\n');
    std::fs::write(destination, text)
        .with_context(|| format!("writing {}", destination.display()))?;
    Ok(all.len())
}

pub fn set_level(level: &str) -> Result<()> {
    if !valid_level(level) {
        bail!("unknown level `{level}`; use one of {}", LEVELS.join(", "));
    }
    let store = Store::open().context("there is no config directory to keep the level in")?;
    store
        .set(LEVEL_KEY, level)
        .with_context(|| format!("writing {}", store.path().display()))
}

pub fn current_level() -> String {
    file_level(Store::open().as_ref())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_rotation_size_follows_the_measured_line_length() {
        let dir = std::env::temp_dir().join(format!("gcad-log-measure-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let writer = open_file(&dir, 1 << 20, 2).expect("file");
        let subscriber = tracing_subscriber::fmt()
            .with_writer(writer)
            .with_ansi(false)
            .finish();
        tracing::subscriber::with_default(subscriber, || {
            for i in 0..200 {
                tracing::info!(operation = "build", seconds = 0.123456_f64, index = i, "end");
                tracing::info!(file = "examples/parts/plate.gcad", "start");
            }
        });
        let text = std::fs::read_to_string(dir.join(FILE_NAME)).expect("log");
        let count = text.lines().count() as u64;
        let mean = text.len() as u64 / count;
        assert!(
            mean * 2 > MEASURED_LINE_BYTES && mean < MEASURED_LINE_BYTES * 2,
            "mean {mean} bytes per line against the constant {MEASURED_LINE_BYTES}"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn rotation_keeps_the_configured_count() {
        let dir = std::env::temp_dir().join(format!("gcad-log-rotate-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let writer = open_file(&dir, 200, 2).expect("file");
        let mut file = Handle(&writer);
        for _ in 0..100 {
            writeln!(file, "a line of text for the rotation test").expect("write");
        }
        let names: Vec<_> = std::fs::read_dir(&dir)
            .expect("dir")
            .filter_map(|e| e.ok()?.file_name().into_string().ok())
            .filter(|name| name != LOCK_NAME)
            .collect();
        assert_eq!(names.len(), 3, "{names:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_panic_line_carries_the_cause_the_place_and_the_backtrace() {
        let line = panic_line("the cause", "src/a.rs:7", "0: frame_one\n1: frame_two");
        assert_eq!(
            line,
            "panic at src/a.rs:7: the cause\n0: frame_one\n1: frame_two"
        );
    }

    #[test]
    fn levels_are_checked() {
        assert!(valid_level("debug"));
        assert!(!valid_level("loud"));
    }

    #[test]
    fn secret_settings_are_redacted_in_the_startup_block() {
        let dir = std::env::temp_dir().join(format!("gcad-log-redact-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let store = Store::at(dir.join("view.toml"));
        store.set("remote.token", "CANARY").expect("set");
        store.set("units", "mm").expect("set");
        let shown = redacted_settings(&store);
        assert!(shown.iter().all(|(_, v)| v != "CANARY"));
        assert!(shown.iter().any(|(n, v)| n == "units" && v == "mm"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}

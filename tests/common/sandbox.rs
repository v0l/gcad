use std::ffi::OsStr;
use std::path::Path;
use std::process::Command;

pub fn sandboxed(program: impl AsRef<OsStr>) -> Command {
    let home = Path::new(env!("CARGO_TARGET_TMPDIR")).join("gcad-home");
    let mut command = Command::new(program);
    command
        .env("GCAD_CONFIG_DIR", home.join("config"))
        .env("GCAD_DATA_DIR", home.join("data"));
    command
}

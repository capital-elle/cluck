// Each test binary that includes this module uses only some of it.
#![allow(dead_code)]

use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

/// The directory holding the real libcluck.a, which end-to-end tests link against:
/// `CLUCK_RUNTIME_DIR`, or the in-tree `runtime/build` when that is unset or empty.
pub fn runtime_dir() -> PathBuf {
    let dir = std::env::var_os("CLUCK_RUNTIME_DIR")
        .filter(|dir| !dir.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("runtime/build"));
    let dir = std::path::absolute(dir).expect("runtime directory path should be absolute");
    assert!(
        dir.join("libcluck.a").is_file(),
        "end-to-end tests link libcluck, but {} has no libcluck.a. Build it with \
         `cmake -S runtime -B runtime/build && cmake --build runtime/build --target cluck`, \
         or set CLUCK_RUNTIME_DIR to another build directory",
        dir.display()
    );
    dir
}

/// Compile and link the CLU files in `dir` with `cluck build` against the real libcluck, passing
/// `extra` after them, and return the executable's path.
pub fn build_in(dir: &Path, files: &[&str], extra: &[&OsStr]) -> PathBuf {
    let (built, executable) = try_build_in(dir, files, extra);
    assert!(
        built.status.success(),
        "{}",
        String::from_utf8_lossy(&built.stderr)
    );
    executable
}

/// Like `build_in`, but return what `cluck build` did, which may be to fail.
pub fn try_build_in(dir: &Path, files: &[&str], extra: &[&OsStr]) -> (Output, PathBuf) {
    let executable = dir.join("program");
    let built = Command::new(env!("CARGO_BIN_EXE_cluck"))
        .current_dir(dir)
        .arg("build")
        .args(files)
        .args(extra)
        .arg("--runtime-dir")
        .arg(runtime_dir())
        .arg("-o")
        .arg(&executable)
        .output()
        .expect("cluck should execute");
    (built, executable)
}

/// Compile and link a program with `cluck build` against the real libcluck, then run it.
pub fn build_and_run(src: &str) -> Output {
    let directory = tempfile::tempdir().unwrap();
    let dir = directory.path();
    fs::write(dir.join("main.clu"), src).unwrap();
    Command::new(build_in(dir, &["main.clu"], &[]))
        .output()
        .expect("compiled program should execute")
}

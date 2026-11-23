use std::fs;
use std::path::PathBuf;
use std::process::{Command, Output};

/// The directory holding the real libcluck.a, which end-to-end tests link against:
/// `CLUCK_RUNTIME_DIR`, or the in-tree `runtime/build` when that is unset or empty.
fn runtime_dir() -> PathBuf {
    let dir = std::env::var_os("CLUCK_RUNTIME_DIR")
        .filter(|dir| !dir.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("runtime/build"));
    assert!(
        dir.join("libcluck.a").is_file(),
        "end-to-end tests link libcluck, but {} has no libcluck.a. Build it with \
         `cmake -S runtime -B runtime/build && cmake --build runtime/build --target cluck`, \
         or set CLUCK_RUNTIME_DIR to another build directory",
        dir.display()
    );
    dir
}

/// Compile and link a program with `cluck build` against the real libcluck, then run it.
pub fn build_and_run(src: &str) -> Output {
    let directory = tempfile::tempdir().unwrap();
    let dir = directory.path();
    let main = dir.join("main.clu");
    fs::write(&main, src).unwrap();
    let executable = dir.join("program");
    let built = Command::new(env!("CARGO_BIN_EXE_cluck"))
        .arg("build")
        .arg(&main)
        .arg("--runtime-dir")
        .arg(runtime_dir())
        .arg("-o")
        .arg(&executable)
        .output()
        .expect("cluck should execute");
    assert!(
        built.status.success(),
        "{}",
        String::from_utf8_lossy(&built.stderr)
    );

    Command::new(&executable)
        .output()
        .expect("compiled program should execute")
}

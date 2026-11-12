//! Invoke the host C++ driver with the CLU runtime and its dependencies.

use clap::Args;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Command;

#[derive(Args, Debug)]
pub struct LinkOptions {
    /// Directory containing libcluck.a (or set CLUCK_RUNTIME_DIR).
    #[arg(long)]
    pub runtime_dir: Option<PathBuf>,
    /// Explicit garbage collector library path (otherwise use local libgc.a or -lgc).
    #[arg(long)]
    pub gc_library: Option<PathBuf>,
    /// Host C++ compiler driver used for linking.
    #[arg(long, default_value = "c++")]
    pub driver: OsString,
    /// Driver argument appended after objects and libraries; repeat as needed.
    #[arg(long, allow_hyphen_values = true)]
    pub driver_arg: Vec<OsString>,
    /// Executable output path.
    #[arg(short, long, default_value = "a.out")]
    pub output: PathBuf,
    /// Print the driver command before executing it.
    #[arg(short, long)]
    pub verbose: bool,
}

impl LinkOptions {
    pub fn command(&self, objects: &[PathBuf]) -> Result<Command, String> {
        if objects.is_empty() {
            return Err("no object files to link".into());
        }
        let runtime_dir = self.runtime_dir()?;
        let runtime = runtime_dir.join("libcluck.a");
        let gc = self.gc_library.clone().or_else(|| {
            let installed = runtime_dir.join("libgc.a");
            installed.is_file().then_some(installed)
        });
        for path in objects.iter().chain([&runtime]).chain(gc.iter()) {
            if !path.is_file() {
                if path == &runtime {
                    return Err(format!(
                        "runtime library not found in runtime directory '{}': \
                         expected libcluck.a (set --runtime-dir or CLUCK_RUNTIME_DIR)",
                        runtime_dir.display()
                    ));
                }
                return Err(format!("link input does not exist: {}", path.display()));
            }
            if same_file(path, &self.output) {
                return Err("output must not overwrite a link input".into());
            }
        }
        let mut command = Command::new(&self.driver);
        command.args(objects).arg(runtime);
        if let Some(gc) = gc {
            command.arg(gc);
        } else {
            command.arg("-lgc");
        }
        #[cfg(target_os = "linux")]
        command.arg("-ldl");
        #[cfg(all(unix, not(target_os = "macos")))]
        command.arg("-pthread");
        command.args(&self.driver_arg);
        command.arg("-o").arg(&self.output);
        Ok(command)
    }

    /// Resolve the runtime directory from `--runtime-dir`, then `CLUCK_RUNTIME_DIR`,
    /// ignoring empty values so they never silently mean the current directory.
    fn runtime_dir(&self) -> Result<PathBuf, String> {
        self.runtime_dir
            .clone()
            .filter(|path| !path.as_os_str().is_empty())
            .or_else(|| {
                std::env::var_os("CLUCK_RUNTIME_DIR")
                    .filter(|value| !value.is_empty())
                    .map(PathBuf::from)
            })
            .ok_or_else(|| {
                "specify --runtime-dir or set CLUCK_RUNTIME_DIR \
                 to the directory containing libcluck.a"
                    .into()
            })
    }

    pub fn link(&self, objects: &[PathBuf]) -> Result<(), String> {
        let mut command = self.command(objects)?;
        if self.verbose {
            eprintln!("{command:?}");
        }
        let status = command.status().map_err(|error| {
            format!(
                "could not execute C++ driver {:?}: {error}; \
                 install a C++ toolchain or select one with --driver",
                self.driver
            )
        })?;
        if !status.success() {
            return Err(format!("C++ driver {:?} failed ({status})", self.driver));
        }
        Ok(())
    }
}

/// Compare literal paths, or canonical paths when both already exist.
/// Canonical comparison resolves symlinks and relative path aliases.
pub fn same_file(left: &Path, right: &Path) -> bool {
    left == right || matches!((left.canonicalize(), right.canonicalize()), (Ok(a), Ok(b)) if a == b)
}

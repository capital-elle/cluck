//! Invoke the host C++ driver with the CLU runtime and its dependencies.

use clap::Args;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Command;

#[derive(Args, Debug)]
pub struct LinkOptions {
    /// Directory containing libcluck.a (or set CLUCK_RUNTIME_DIR); otherwise check ../lib or system paths.
    #[arg(long)]
    pub runtime_dir: Option<PathBuf>,
    /// Host C++ compiler driver used for linking.
    #[arg(long, default_value = "c++")]
    pub driver: OsString,
    /// Driver argument appended after objects and libraries; repeat as needed.
    #[arg(long, allow_hyphen_values = true)]
    pub driver_arg: Vec<OsString>,
    /// Additional library archive, linked before the CLU runtime; repeat as needed.
    #[arg(long = "library")]
    pub libraries: Vec<PathBuf>,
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
        let runtime_dir = self.runtime_dir();
        let runtime = runtime_dir.as_ref().map(|dir| dir.join("libcluck.a"));
        for path in objects.iter().chain(&self.libraries).chain(runtime.iter()) {
            if !path.is_file() {
                if Some(path) == runtime.as_ref() {
                    return Err(format!(
                        "runtime library not found in runtime directory '{}': \
                         expected libcluck.a (set --runtime-dir or CLUCK_RUNTIME_DIR)",
                        runtime_dir.as_ref().unwrap().display()
                    ));
                }
                return Err(format!("link input does not exist: {}", path.display()));
            }
            if same_file(path, &self.output) {
                return Err("output must not overwrite a link input".into());
            }
        }
        let mut command = Command::new(&self.driver);
        command.args(objects).args(&self.libraries);
        if let Some(runtime) = runtime {
            command.arg(runtime);
        } else {
            command.arg("-lcluck");
        }
        #[cfg(target_os = "macos")]
        command.args(["-framework", "CoreFoundation"]);
        #[cfg(target_os = "linux")]
        command.arg("-ldl");
        // Real operations can lower to libm calls such as `pow`, `fma` and `trunc`, which C drivers
        // don't link implicitly.
        // macOS and Haiku have no separate libm, and Haiku's linker rejects `-lm`.
        #[cfg(all(unix, not(any(target_os = "macos", target_os = "haiku"))))]
        command.arg("-lm");
        #[cfg(all(unix, not(target_os = "macos")))]
        command.arg("-pthread");
        command.args(&self.driver_arg);
        command.arg("-o").arg(&self.output);
        Ok(command)
    }

    /// Resolve the runtime directory from `--runtime-dir`, then `CLUCK_RUNTIME_DIR`,
    /// ignoring empty values so they never silently mean the current directory,
    /// then `../lib` relative to the executable if it contains `libcluck.a`.
    fn runtime_dir(&self) -> Option<PathBuf> {
        self.runtime_dir_with_env(
            std::env::var_os("CLUCK_RUNTIME_DIR"),
            std::env::current_exe().ok().as_deref(),
        )
    }

    fn runtime_dir_with_env(
        &self,
        env_dir: Option<OsString>,
        exe: Option<&Path>,
    ) -> Option<PathBuf> {
        self.runtime_dir
            .clone()
            .filter(|path| !path.as_os_str().is_empty())
            .or_else(|| env_dir.filter(|value| !value.is_empty()).map(PathBuf::from))
            .or_else(|| exe.and_then(bundled_runtime_dir))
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

/// Compare paths, resolving existing files or their parent directories.
pub fn same_file(left: &Path, right: &Path) -> bool {
    fn resolved(path: &Path) -> Option<PathBuf> {
        path.canonicalize().ok().or_else(|| {
            let parent = path
                .parent()
                .filter(|p| !p.as_os_str().is_empty())
                .unwrap_or(Path::new("."));
            Some(parent.canonicalize().ok()?.join(path.file_name()?))
        })
    }
    left == right || matches!((resolved(left), resolved(right)), (Some(a), Some(b)) if a == b)
}

/// Look for `../lib/libcluck.a` next to the executable (checking the resolved
/// symlink target first for Homebrew Cellar installs, then the original path)
/// so unpacked release archives and prefix installs work without `--runtime-dir`.
fn bundled_runtime_dir(exe: &Path) -> Option<PathBuf> {
    let lib_dir = |path: &Path| {
        let dir = path.parent()?.parent()?.join("lib");
        dir.join("libcluck.a").is_file().then_some(dir)
    };
    exe.canonicalize()
        .ok()
        .and_then(|resolved| lib_dir(&resolved))
        .or_else(|| lib_dir(exe))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn options(runtime_dir: Option<PathBuf>) -> LinkOptions {
        LinkOptions {
            runtime_dir,
            driver: "c++".into(),
            driver_arg: vec![],
            libraries: vec![],
            output: PathBuf::from("a.out"),
            verbose: false,
        }
    }

    #[test]
    fn bundled_runtime_is_found_relative_to_executable() {
        let dir = tempfile::tempdir().unwrap();
        let exe = dir.path().join("bin/cluck");
        let lib = dir.path().join("lib");
        fs::create_dir_all(exe.parent().unwrap()).unwrap();
        fs::create_dir_all(&lib).unwrap();
        fs::write(&exe, "").unwrap();
        assert_eq!(bundled_runtime_dir(&exe), None);

        fs::write(lib.join("libcluck.a"), "").unwrap();
        let canonical_lib = lib.canonicalize().unwrap();
        assert_eq!(bundled_runtime_dir(&exe), Some(canonical_lib.clone()));

        assert_eq!(
            options(None).runtime_dir_with_env(None, Some(&exe)),
            Some(canonical_lib.clone())
        );
        assert_eq!(
            options(None).runtime_dir_with_env(Some(OsString::new()), Some(&exe)),
            Some(canonical_lib)
        );
    }

    #[cfg(unix)]
    #[test]
    fn bundled_runtime_follows_executable_symlink() {
        let dir = tempfile::tempdir().unwrap();
        let cellar_bin = dir.path().join("Cellar/cluck/0.1.0/bin");
        let cellar_lib = dir.path().join("Cellar/cluck/0.1.0/lib");
        let prefix_bin = dir.path().join("bin");
        fs::create_dir_all(&cellar_bin).unwrap();
        fs::create_dir_all(&cellar_lib).unwrap();
        fs::create_dir_all(&prefix_bin).unwrap();

        let real_exe = cellar_bin.join("cluck");
        fs::write(&real_exe, "").unwrap();
        fs::write(cellar_lib.join("libcluck.a"), "").unwrap();

        let link = prefix_bin.join("cluck");
        std::os::unix::fs::symlink(&real_exe, &link).unwrap();

        let expected = cellar_lib.canonicalize().unwrap();
        assert_eq!(bundled_runtime_dir(&link), Some(expected));
    }

    #[cfg(unix)]
    #[test]
    fn bundled_runtime_falls_back_to_original_prefix_when_target_has_no_runtime() {
        let dir = tempfile::tempdir().unwrap();
        let target_bin = dir.path().join("elsewhere/bin");
        let prefix_bin = dir.path().join("prefix/bin");
        let prefix_lib = dir.path().join("prefix/lib");
        fs::create_dir_all(&target_bin).unwrap();
        fs::create_dir_all(&prefix_bin).unwrap();
        fs::create_dir_all(&prefix_lib).unwrap();

        let real_exe = target_bin.join("cluck");
        fs::write(&real_exe, "").unwrap();
        fs::write(prefix_lib.join("libcluck.a"), "").unwrap();

        let link = prefix_bin.join("cluck");
        std::os::unix::fs::symlink(&real_exe, &link).unwrap();

        assert_eq!(bundled_runtime_dir(&link), Some(prefix_lib));
    }

    #[test]
    fn bundled_runtime_falls_back_when_executable_cannot_be_canonicalized() {
        let dir = tempfile::tempdir().unwrap();
        let lib = dir.path().join("lib");
        fs::create_dir_all(&lib).unwrap();
        fs::write(lib.join("libcluck.a"), "").unwrap();

        let deleted_exe = dir.path().join("bin/cluck (deleted)");
        assert_eq!(bundled_runtime_dir(&deleted_exe), Some(lib));
    }

    #[test]
    fn explicit_runtime_overrides_bundled_runtime() {
        let dir = tempfile::tempdir().unwrap();
        let exe = dir.path().join("bin/cluck");
        let lib = dir.path().join("lib");
        fs::create_dir_all(exe.parent().unwrap()).unwrap();
        fs::create_dir_all(&lib).unwrap();
        fs::write(&exe, "").unwrap();
        fs::write(lib.join("libcluck.a"), "").unwrap();

        let from_env = PathBuf::from("/from/env");
        assert_eq!(
            options(None).runtime_dir_with_env(Some(from_env.clone().into_os_string()), Some(&exe)),
            Some(from_env.clone())
        );

        let from_flag = PathBuf::from("/from/flag");
        assert_eq!(
            options(Some(from_flag.clone()))
                .runtime_dir_with_env(Some(from_env.into_os_string()), Some(&exe)),
            Some(from_flag)
        );
    }
}

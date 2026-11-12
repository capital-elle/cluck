use std::fs;
use std::process::Command;

fn cluck() -> Command {
    Command::new(env!("CARGO_BIN_EXE_cluck"))
}

#[test]
fn missing_objects_are_reported_before_invoking_driver() {
    let dir = tempfile::tempdir().unwrap();
    let result = cluck()
        .args(["link", "missing.o", "--runtime-dir"])
        .arg(dir.path())
        .output()
        .unwrap();
    assert!(!result.status.success());
    insta::assert_snapshot!(String::from_utf8(result.stderr).unwrap(), @"error: link input does not exist: missing.o");
}

#[cfg(unix)]
#[test]
fn driver_receives_paths_with_spaces_and_reports_failures() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let runtime = dir.path().join("runtime with spaces");
    fs::create_dir(&runtime).unwrap();
    for name in ["input.clu.o", "libcluck.a", "libgc.a"] {
        fs::write(runtime.join(name), "").unwrap();
    }
    let script = dir.path().join("driver");
    fs::write(
        &script,
        "#!/bin/sh\nfor arg do printf '%s\\n' \"$arg\"; done\nexit 7\n",
    )
    .unwrap();
    fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).unwrap();
    let output = dir.path().join("program with spaces");
    let result = cluck()
        .arg("link")
        .arg(runtime.join("input.clu.o"))
        .arg("--runtime-dir")
        .arg(&runtime)
        .arg("--driver")
        .arg(&script)
        .arg("--driver-arg=-custom")
        .arg("-o")
        .arg(&output)
        .output()
        .unwrap();
    assert!(!result.status.success());
    let stdout = String::from_utf8(result.stdout).unwrap();
    let args: Vec<_> = stdout.lines().collect();
    assert_eq!(args[args.len() - 3], "-custom");
    assert_eq!(args[0], runtime.join("input.clu.o").to_str().unwrap());
    assert_eq!(args[1], runtime.join("libcluck.a").to_str().unwrap());
    assert_eq!(args[2], runtime.join("libgc.a").to_str().unwrap());
    assert_eq!(args[args.len() - 2], "-o");
    assert_eq!(args[args.len() - 1], output.to_str().unwrap());
    assert!(String::from_utf8(result.stderr)
        .unwrap()
        .contains("exit status: 7"));
}

#[test]
fn link_requires_objects() {
    assert!(!cluck().arg("link").output().unwrap().status.success());
}

#[cfg(unix)]
#[test]
fn build_compiles_multiple_sources_but_does_not_link_specifications() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let runtime = dir.path();
    for name in ["libcluck.a", "libgc.a"] {
        fs::write(runtime.join(name), "").unwrap();
    }
    let main = runtime.join("main.clu");
    let helper = runtime.join("helper.clu");
    let spec = runtime.join("interface.spc");
    fs::write(
        &main,
        "start_up = proc() returns (int)\nreturn (answer())\nend start_up\n",
    )
    .unwrap();
    fs::write(
        &helper,
        "answer = proc() returns (int)\nreturn (42)\nend answer\n",
    )
    .unwrap();
    fs::write(&spec, "external = proc()\nend external\n").unwrap();
    let script = runtime.join("driver");
    fs::write(
        &script,
        "#!/bin/sh\nfor arg do printf '%s\\n' \"$arg\"; done\n",
    )
    .unwrap();
    fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).unwrap();
    let result = cluck()
        .arg("build")
        .args([&main, &helper, &spec])
        .arg("--runtime-dir")
        .arg(runtime)
        .arg("--driver")
        .arg(&script)
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    assert!(runtime.join("main.clu.o").is_file());
    assert!(runtime.join("helper.clu.o").is_file());
    assert!(!runtime.join("interface.spc.o").exists());
    let stdout = String::from_utf8(result.stdout).unwrap();
    assert!(stdout
        .lines()
        .any(|line| line == runtime.join("main.clu.o").to_str().unwrap()));
    assert!(stdout
        .lines()
        .any(|line| line == runtime.join("helper.clu.o").to_str().unwrap()));
    assert!(!stdout.lines().any(|line| line.ends_with("interface.spc.o")));

    // A stale object must never cause a failed compilation to reach the driver.
    fs::write(
        &main,
        "start_up = proc() returns (int)\nreturn (missing)\nend start_up\n",
    )
    .unwrap();
    let failed = cluck()
        .arg("build")
        .arg(&main)
        .arg("--driver")
        .arg(&script)
        .arg("--runtime-dir")
        .arg(runtime)
        .output()
        .unwrap();
    assert!(!failed.status.success());
    let stderr = String::from_utf8(failed.stderr).unwrap();
    assert!(stderr.contains("compilation failed; executable was not linked"));
    assert!(!String::from_utf8(failed.stdout)
        .unwrap()
        .lines()
        .any(|line| line.ends_with("libcluck.a")));
}

#[test]
fn build_rejects_overwriting_source() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("main.clu");
    fs::write(&source, "preserve me").unwrap();
    let result = cluck()
        .arg("build")
        .arg(&source)
        .arg("-o")
        .arg(&source)
        .output()
        .unwrap();
    assert!(!result.status.success());
    insta::assert_snapshot!(String::from_utf8(result.stderr).unwrap(), @"error: output must not overwrite a source file");
    assert_eq!(fs::read_to_string(source).unwrap(), "preserve me");
}

#[test]
fn collector_selection_uses_local_archive_or_system_library() {
    use cluck::link::LinkOptions;
    let dir = tempfile::tempdir().unwrap();
    let runtime = dir.path();
    let object = runtime.join("main.o");
    fs::write(&object, "").unwrap();
    fs::write(runtime.join("libcluck.a"), "").unwrap();
    let mut options = LinkOptions {
        runtime_dir: Some(runtime.into()),
        gc_library: None,
        libraries: vec![],
        driver: "c++".into(),
        driver_arg: vec![],
        output: runtime.join("demo"),
        verbose: false,
    };
    let collector = |options: &LinkOptions| {
        options
            .command(std::slice::from_ref(&object))
            .unwrap()
            .get_args()
            .nth(2)
            .unwrap()
            .to_owned()
    };
    options.driver_arg = vec!["-lextra".into()];
    let command = options.command(std::slice::from_ref(&object)).unwrap();
    let args: Vec<_> = command.get_args().collect();
    assert_eq!(args[0], object.as_os_str());
    assert_eq!(args[args.len() - 3], "-lextra");

    // A dependency's build layout must not affect collector discovery.
    fs::create_dir_all(runtime.join("_deps/bdwgc-build")).unwrap();
    fs::write(runtime.join("_deps/bdwgc-build/libgc.a"), "").unwrap();
    insta::assert_snapshot!(collector(&options).to_string_lossy(), @"-lgc");

    let local = runtime.join("libgc.a");
    fs::write(&local, "").unwrap();
    assert_eq!(collector(&options), local.as_os_str());

    let explicit = runtime.join("custom-gc.a");
    fs::write(&explicit, "").unwrap();
    options.gc_library = Some(explicit.clone());
    assert_eq!(collector(&options), explicit.as_os_str());

    // A bad explicit override is an error, even when local libgc.a exists.
    fs::remove_file(&explicit).unwrap();
    let error = options.command(&[object]).unwrap_err();
    assert_eq!(
        error,
        format!("link input does not exist: {}", explicit.display())
    );
}

#[test]
fn empty_runtime_environment_does_not_select_current_directory() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(
        dir.path().join("main.clu"),
        "start_up = proc() returns (int)\nreturn (42)\nend start_up\n",
    )
    .unwrap();
    fs::write(dir.path().join("libcluck.a"), "").unwrap();
    let result = cluck()
        .current_dir(dir.path())
        .env("CLUCK_RUNTIME_DIR", "")
        .args(["build", "main.clu"])
        .output()
        .unwrap();
    assert!(!result.status.success());
    insta::assert_snapshot!(String::from_utf8(result.stderr).unwrap(), @"error: specify --runtime-dir or set CLUCK_RUNTIME_DIR to the directory containing libcluck.a");
}

#[test]
fn missing_runtime_identifies_the_runtime_directory() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(
        dir.path().join("main.clu"),
        "start_up = proc() returns (int)\nreturn (42)\nend start_up\n",
    )
    .unwrap();
    let result = cluck()
        .current_dir(dir.path())
        .args(["build", "main.clu", "--runtime-dir", "."])
        .output()
        .unwrap();
    assert!(!result.status.success());
    insta::assert_snapshot!(String::from_utf8(result.stderr).unwrap(), @"error: runtime library not found in runtime directory '.': expected libcluck.a (set --runtime-dir or CLUCK_RUNTIME_DIR)");
}

#[test]
fn build_preserves_assembly_when_output_collides_with_it() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(
        dir.path().join("main.clu"),
        "start_up = proc() returns (int)\nreturn (42)\nend start_up\n",
    )
    .unwrap();
    fs::write(dir.path().join("main.clu.s"), "existing assembly").unwrap();
    let result = cluck()
        .current_dir(dir.path())
        .args(["build", "main.clu", "--emit-assembly", "-o", "./main.clu.s"])
        .output()
        .unwrap();
    assert!(!result.status.success());
    insta::assert_snapshot!(String::from_utf8(result.stderr).unwrap(), @"error: output must not overwrite an assembly file");
    assert_eq!(
        fs::read_to_string(dir.path().join("main.clu.s")).unwrap(),
        "existing assembly"
    );
    assert!(!dir.path().join("main.clu.o").exists());
}

#[test]
fn rejected_build_preserves_existing_object() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(
        dir.path().join("main.clu"),
        "start_up = proc() returns (int)\nreturn (42)\nend start_up\n",
    )
    .unwrap();
    let object = dir.path().join("main.clu.o");
    fs::write(&object, "existing object").unwrap();
    let result = cluck()
        .current_dir(dir.path())
        .args(["build", "main.clu", "-o", "./main.clu.o"])
        .output()
        .unwrap();
    assert!(!result.status.success());
    insta::assert_snapshot!(String::from_utf8(result.stderr).unwrap(), @"error: output must not overwrite an object file");
    assert_eq!(fs::read_to_string(object).unwrap(), "existing object");
}

#[test]
fn additional_libraries_precede_runtime_and_driver_arguments() {
    use cluck::link::LinkOptions;
    let dir = tempfile::tempdir().unwrap();
    for name in ["main.o", "extra.a", "libcluck.a", "libgc.a"] {
        fs::write(dir.path().join(name), "").unwrap();
    }
    let options = LinkOptions {
        runtime_dir: Some(dir.path().into()),
        gc_library: None,
        driver: "c++".into(),
        driver_arg: vec!["-lafter".into()],
        libraries: vec![dir.path().join("extra.a")],
        output: dir.path().join("demo"),
        verbose: false,
    };
    let command = options.command(&[dir.path().join("main.o")]).unwrap();
    let args: Vec<_> = command.get_args().collect();
    for (arg, name) in args
        .iter()
        .zip(["main.o", "extra.a", "libcluck.a", "libgc.a"])
    {
        assert_eq!(*arg, dir.path().join(name));
    }
    assert_eq!(args[args.len() - 3], "-lafter");
}

use std::fs;
use std::process::Command;

#[test]
fn misplaced_subcommands_have_a_useful_error() {
    for name in ["build", "link", "compile", "help"] {
        let result = Command::new(env!("CARGO_BIN_EXE_cluck"))
            .args(["--emit-assembly", name, "x.clu"])
            .output()
            .unwrap();
        assert_eq!(result.status.code(), Some(2));
        let stderr = String::from_utf8(result.stderr).unwrap();
        assert!(
            stderr.contains("subcommands must precede their options"),
            "{stderr}"
        );
        assert!(stderr.contains(&format!("use './{name}'")), "{stderr}");
    }
}

#[test]
fn reserved_filenames_can_be_compiled_with_an_explicit_path() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(
        dir.path().join("build"),
        "answer = proc() returns (int)\nreturn (42)\nend answer\n",
    )
    .unwrap();
    let result = Command::new(env!("CARGO_BIN_EXE_cluck"))
        .current_dir(dir.path())
        .args(["--emit-assembly", "./build"])
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    assert!(dir.path().join("build.o").is_file());
}

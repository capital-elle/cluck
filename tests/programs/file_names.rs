use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::process::Command;

use super::{build_and_run, common, stdout_and_exit_code};

#[test]
fn output_preserves_the_version_falls_back_and_resignals_ambiguous_names() {
    let object_path = include_str!("../../src/codegen/test_inputs/good/file_name.clu");
    let program = r#"
        start_up = proc () returns (int)
            out: stream := stream$primary_output()
            stream$putl(out, object_path("src//pond.clu.3"))
            stream$putl(out, object_path("not-a-directory/in.txt"))
            stream$putl(out, object_path("missing/in.txt"))
            stream$putl(out, object_path("duck."))
                except when bad_format: stream$putl(out, "ambiguous") end
            return (0)
        end start_up
    "#;
    let directory = tempfile::tempdir().unwrap();
    let dir = directory.path();
    fs::create_dir(dir.join("src")).unwrap();
    let blocker = dir.join("not-a-directory");
    fs::write(&blocker, "data").unwrap();
    fs::set_permissions(&blocker, fs::Permissions::from_mode(0o755)).unwrap();
    fs::write(dir.join("main.clu"), [object_path, program].concat()).unwrap();
    let executable = common::build_in(dir, &["main.clu"], &[]);
    let output = Command::new(executable).current_dir(dir).output().unwrap();
    assert_eq!(
        stdout_and_exit_code(output),
        ("src/pond.o.3\nin.o\nin.o\nambiguous\n".to_owned(), Some(0))
    );
}

#[test]
fn file_names_survive_storage_boxing_and_reconstruction() {
    let program = r#"
        start_up = proc () returns (int)
            fn = file_name
            parse: proctype (string) returns (fn) signals (bad_format) := fn$parse
            t: fn := fn$make_temp("", "duck", "nest")
            names: array[fn] := array[fn]$[parse("a/b/archive.tar.gz"), t]
            boxed: any := names[1]
            f: fn := force[fn](boxed)
            if f ~= fn$create("a//b/", "archive", "tar", "gz") then return (1) end
            if f.name ~= "archive" cor f.suffix ~= "tar" cor f.other ~= "gz" then return (2) end
            if fn$copy(f) ~= fn$create(f.dir, f.name, f.suffix, f.other) then return (3) end
            if ~fn$similar(names[2], parse(fn$unparse(t))) then return (4) end
            fn$create("", "a.", "b", "")
                except when bad_format: return (0) end
            return (5)
        end start_up
    "#;
    assert_eq!(build_and_run(program), (String::new(), Some(0)));
}

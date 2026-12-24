//! Reading and writing files, standard streams and string streams.

use std::fs;
use std::io::Write;
use std::process::{Command, Output, Stdio};

use super::common;

/// Build `src` and run it in a directory holding `files`, with `input` on standard input.
fn run_with(src: &str, files: &[(&str, &str)], input: &str) -> (tempfile::TempDir, Output) {
    let directory = tempfile::tempdir().unwrap();
    let dir = directory.path();
    fs::write(dir.join("main.clu"), src).unwrap();
    let program = common::build_in(dir, &["main.clu"], &[]);
    for (name, contents) in files {
        fs::write(dir.join(name), contents).unwrap();
    }
    let mut child = Command::new(program)
        .current_dir(dir)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(input.as_bytes())
        .unwrap();
    let output = child.wait_with_output().unwrap();
    (directory, output)
}

fn text(bytes: &[u8]) -> &str {
    std::str::from_utf8(bytes).unwrap()
}

#[test]
fn copies_a_file_line_by_line_to_standard_output() {
    let copy_lines = include_str!("../../src/codegen/test_inputs/good/stream_files.clu");
    let program = r#"
        start_up = proc () returns (int)
            input: stream := stream$open(file_name$parse("pond.txt"), "read")
            n: int := copy_lines(input, stream$primary_output())
            stream$close(input)
            return (n)
        end start_up
    "#;
    let (_dir, output) = run_with(
        &[copy_lines, program].concat(),
        &[("pond.txt", "duck\n\ngoose")],
        "",
    );
    assert_eq!(text(&output.stdout), "duck\n\ngoose\n");
    assert_eq!(output.status.code(), Some(3));
}

#[test]
fn string_streams_work_with_the_same_copy_procedure_as_files() {
    let copy_lines = include_str!("../../src/codegen/test_inputs/good/stream_files.clu");
    let copy_text = include_str!("../../src/codegen/test_inputs/good/string_streams.clu");
    let program = r#"
        start_up = proc () returns (int)
            input: stream := stream$create_input("duck\ngoose")
            output: stream := stream$create_output()
            n: int := copy_lines(input, output)
            text: string := stream$get_contents(output)
            stream$reset(output)
            stream$puts(output, "pond")
            stdout: stream := stream$primary_output()
            stream$puts(stdout, text)
            stream$puts(stdout, copy_text(stream$get_contents(output)))
            stream$puts(stdout, copy_text(""))
            stream$get_contents(input)
                except when not_possible (why: string):
                    stream$putl(stdout, why)
                    return (n)
                end
            return (0)
        end start_up
    "#;
    let (stdout, code) = super::build_and_run(&[copy_lines, copy_text, program].concat());
    assert_eq!(stdout, "duck\ngoose\npond\nnot a string output stream\n");
    assert_eq!(code, Some(2));
}

#[test]
fn a_missing_file_can_be_handled() {
    let program = r#"
        start_up = proc () returns (int)
            s: stream := stream$open(file_name$parse("missing.txt"), "read")
                except when not_possible (why: string):
                    stream$putl(stream$error_output(), why)
                    return (4)
                end
            return (0)
        end start_up
    "#;
    let (_dir, output) = run_with(program, &[], "");
    assert_eq!(text(&output.stderr), "No such file or directory\n");
    assert_eq!(text(&output.stdout), "");
    assert_eq!(output.status.code(), Some(4));
}

#[test]
fn splits_standard_input_into_fields_and_appends_them_to_a_file() {
    let program = r#"
        start_up = proc () returns (int)
            input: stream := stream$primary_input()
            out: stream := stream$open(file_name$parse("log.txt"), "append")
            while ~stream$empty(input) do
                field: string := stream$gets(input, ",\n")
                if stream$peekc(input) = ',' then stream$putl(out, field)
                    else stream$puts(out, field || "!") end
                    except when end_of_file: stream$puts(out, field || "?") end
                stream$getc(input)
                    except when end_of_file: end
            end
            stream$close(out)
            stream$putl(out, "too late")
                except when not_possible (why: string):
                    stream$putl(stream$primary_output(), why)
                end
            return (0)
        end start_up
    "#;
    let (dir, output) = run_with(program, &[("log.txt", "old\n")], "a,,b\nc");
    assert_eq!(text(&output.stdout), "stream is closed\n");
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(
        fs::read_to_string(dir.path().join("log.txt")).unwrap(),
        "old\na\n\nb!c?"
    );
}

#[test]
fn a_temporary_file_can_be_read_back_by_name() {
    let program = r#"
        start_up = proc () returns (int)
            temp: file_name := file_name$make_temp("", "duck", "nest")
            out: stream := stream$open(temp, "write")
            if out.name ~= temp then return (1) end
            stream$puts(out, "quack")
            stream$close(out)
            input: stream := stream$open(temp, "read")
            if stream$getl(input) ~= "quack" then return (2) end
            return (0)
        end start_up
    "#;
    let (_dir, output) = run_with(program, &[], "");
    assert_eq!(text(&output.stderr), "");
    assert_eq!(output.status.code(), Some(0));
}

#[test]
fn prints_a_table_with_line_numbers() {
    let program = r#"
        start_up = proc () returns (int)
            input: stream := stream$primary_input()
            out: stream := stream$primary_output()
            while true do
                line: int := stream$get_lineno(input)
                name: string := stream$gets(input, " ")
                stream$getc(input)
                price: string := stream$getl(input)
                stream$putright(out, int$unparse(line), 3)
                stream$putspace(out, 1)
                stream$putleft(out, name, 6)
                stream$putzero(out, price, 6)
                stream$putl(out, "")
            end except when end_of_file: end
            stream$putleft(out, "duck", -1)
                except when negative_field_width: stream$putl(out, "negative")
                       when not_possible (why: string): stream$putl(out, why)
                end
            stream$putright(input, "duck", 6)
                except when not_possible (why: string): stream$putl(out, why) end
            return (stream$get_line_length(out))
                except when no_limit: return (stream$get_lineno(input)) end
        end start_up
    "#;
    let (_dir, output) = run_with(program, &[], "duck $1.5\ngosling -20\n");
    assert_eq!(
        text(&output.stdout),
        "  1 duck  $001.5\n  2 gosling-00020\nnegative\nstream is not open for writing\n"
    );
    assert_eq!(output.status.code(), Some(3));
}

#[test]
fn runtime_procedures_change_directories_move_files_and_handle_errors() {
    let change = include_str!("../../src/codegen/test_inputs/good/change_directory.clu");
    let program = r#"
        start_up = proc () returns (int)
            here: string := working_dir()
            if change_directory(".") ~= here then return (1) end
            if change_directory(".\000x") ~= "bad path" then return (2) end
            reason: string := change_directory("missing")
            if reason = "" cor reason = "bad path" cor reason = here then return (3) end
            if user_name() = "" then return (4) end
            src: file_name := file_name$parse("old")
            dest: file_name := file_name$parse("new")
            set_working_dir(file_name$get_dir(src))
            rename_file(src, dest)
            move: proctype (file_name, file_name) signals (not_possible(string)) := rename_file
            missing_source: bool := false
            move(src, dest)
                except when not_possible (why: string): missing_source := why ~= "" end
            if ~missing_source then return (5) end
            moved: stream := stream$open(dest, "read")
            if stream$getl(moved) ~= "contents" then return (6) end
            stream$close(moved)
            remove: proctype (file_name) signals (not_possible(string)) := delete_file
            remove(src)
            remove(dest)
            missing_parent: bool := false
            remove(file_name$parse("missing/file"))
                except when not_possible (why: string): missing_parent := why ~= "" end
            if ~missing_parent then return (7) end
            cd: proctype (string) signals (not_possible(string), bad_format) := set_working_dir
            missing_dir: bool := false
            cd("missing")
                except when not_possible (why: string): missing_dir := why = reason end
            if ~missing_dir then return (8) end
            return (0)
        end start_up
    "#;
    let (dir, output) = run_with(&[change, program].concat(), &[("old", "contents")], "");
    assert_eq!(super::stdout_and_exit_code(output).1, Some(0));
    assert!(!dir.path().join("old").exists());
    assert!(!dir.path().join("new").exists());
}

#[test]
fn terminal_operations_on_pipes_preserve_the_delimiter_and_report_eof() {
    let read_field = include_str!("../../src/codegen/test_inputs/good/terminal_streams.clu");
    let program = r#"
        start_up = proc () returns (int)
            s: stream := stream$primary_input()
            out: stream := stream$primary_output()
            stream$set_input_buffered(s, true)
                except when not_possible (why: string):
                    stream$putl(out, why)
                end
            while true do
                stream$putl(out, read_field(s))
            end except when end_of_file: return (0) end
        end start_up
    "#;
    let (_dir, output) = run_with(&[read_field, program].concat(), &[], "duck;goose;");
    assert_eq!(
        text(&output.stdout),
        "stream is not a terminal input\nduck\ngoose\n"
    );
    assert_eq!(text(&output.stderr), "");
    assert_eq!(output.status.code(), Some(0));
}

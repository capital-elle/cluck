//! Reading and writing files, standard streams and string streams.

use std::fs;
use std::io::Write;
use std::process::{Command, Output, Stdio};

use super::common;

/// Build `src` and run it in a directory holding `files`, with `input` on standard input.
pub(super) fn run_with(
    src: &str,
    files: &[(&str, &str)],
    input: &str,
) -> (tempfile::TempDir, Output) {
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
fn newlines_inside_escape_sequences_do_not_count_as_lines() {
    let program = r#"
        start_up = proc () returns (int)
            name: file_name := file_name$parse("escapes")
            out: stream := stream$open(name, "write")
            stream$putc_image(out, '\033')
            stream$putc_image(out, '\n')
            stream$putl(out, "duck")
            stream$close(out)
            input: stream := stream$open(name, "read")
            if stream$getc_image(input) ~= '\033' then return (10) end
            if stream$getc_image(input) ~= '\n' then return (11) end
            if stream$get_lineno(input) ~= 1 then return (12) end
            if stream$getl(input) ~= "duck" then return (13) end
            return (stream$get_lineno(input))
        end start_up
    "#;
    let (_dir, output) = run_with(program, &[], "");
    assert_eq!(text(&output.stderr), "");
    assert_eq!(output.status.code(), Some(2));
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

#[test]
fn image_streams_round_trip_nested_values_and_preserve_the_file_date() {
    let read_pair = include_str!("../../src/codegen/test_inputs/good/image_decode.clu");
    let program = r#"
        start_up = proc () returns (int)
            pair = record[y, x: int]
            choice = oneof[empty: null, point: pair]
            cell = variant[flag: bool, item: choice]
            parcel = struct[values: array[cell], label: string, flags: sequence[bool]]
            p: pair := pair${x: 24, y: 12}
            v: cell := cell$make_item(choice$make_point(p))
            a: array[cell] := array[cell]$[-2: v, v, cell$make_flag(true)]
            box: parcel := parcel${label: "fondue", flags: sequence[bool]$[true, false], values: a}
            path: file_name := file_name$parse("party.img")
            f: istream := istream$open(path, "write")
            if istream$can_read(f) cor ~istream$can_write(f) then return (1) end
            if istream$copy(f) ~= f cor ~istream$similar(f, f) then return (2) end
            pair$encode(p, f)
            parcel$encode(box, f)
            istream$flush(f)
            stamp: date := date$create_with_tz(24, 12, 2026, 18, 0, 0, "UTC")
            f.date := stamp
            istream$close(f)
            if ~istream$is_closed(f) cor f.name ~= path then return (3) end
            f := istream$open(path, "read")
            if ~date$same_instant(f.date, stamp) cor istream$empty(f) then return (4) end
            q: pair := read_pair(f)
            if q.x ~= 24 cor q.y ~= 12 then return (5) end
            b: parcel := parcel$decode(f)
            if b.label ~= "fondue" cor b.flags ~= box.flags then return (6) end
            if array[cell]$low(b.values) ~= -2 cor ~cell$value_flag(b.values[0]) then return (7) end
            first: pair := choice$value_point(cell$value_item(b.values[-2]))
            second: pair := choice$value_point(cell$value_item(b.values[-1]))
            first.x := 0
            if second.x ~= 24 cor first.y ~= 12 then return (8) end
            if ~istream$empty(f) then return (9) end
            read_pair(f) except when end_of_file: istream$close(f) return (0) end
            return (10)
        end start_up
    "#;
    let (dir, output) = run_with(&[read_pair, program].concat(), &[], "");
    assert_eq!(super::stdout_and_exit_code(output).1, Some(0));
    let bytes = fs::read(dir.path().join("party.img")).unwrap();
    assert_eq!(&bytes[..8], b"CLUCKIM\x01");
    assert_eq!(&bytes[8..17], b"\x0b\x02\0\0\0\0\0\0\0");
    assert_eq!(&bytes[17..27], b"\xff\x03\x18\0\0\0\0\0\0\0");
}

#[test]
fn image_callbacks_use_cluster_operations_and_propagate_signals() {
    let program = r#"
        token = cluster is make, encode, decode, get
            rep = int
            make = proc (x: int) returns (cvt) return (x) end make
            get = proc (x: cvt) returns (int) return (x) end get
            encode = proc (x: cvt, f: istream) signals (not_possible(string))
                if x < 0 then signal not_possible("negative token") end
                int$encode(x + 1, f) resignal not_possible
            end encode
            decode = proc (f: istream) returns (cvt) signals (end_of_file, not_possible(string))
                x: int := int$decode(f) resignal end_of_file, not_possible
                return (x - 1)
            end decode
        end token

        save = proc [t: type] (xs: array[t], f: istream) signals (not_possible(string))
            where t has encode: proctype (t, istream) signals (not_possible(string))
            array[t]$encode(xs, f) resignal not_possible
        end save

        start_up = proc () returns (int)
            path: file_name := file_name$parse("tokens.img")
            f: istream := istream$open(path, "write")
            save[token](array[token]$[token$make(-1)], f)
                except when not_possible (why: string):
                    if why ~= "negative token" then return (1) end
                    istream$reset(f)
                end
            save[token](array[token]$[token$make(41)], f)
            istream$close(f)
            f := istream$open(path, "read")
            load: proctype (istream) returns (array[token]) signals (end_of_file, not_possible(string))
                := array[token]$decode
            if token$get(load(f)[1]) ~= 41 then return (2) end
            istream$reset(f)
            if array[int]$decode(f)[1] ~= 42 then return (3) end
            istream$close(f)
            return (0)
        end start_up
    "#;
    let (_, output) = run_with(program, &[], "");
    assert_eq!(super::stdout_and_exit_code(output).1, Some(0));
}

#[test]
fn image_operations_refuse_process_local_values_without_consuming_bytes() {
    let program = r#"
        start_up = proc () returns (int)
            action = proctype ()
            source = itertype () yields (int)
            path: file_name := file_name$parse("opaque.img")
            f: istream := istream$open(path, "write")
            count: int := 0
            write_text: proctype (stream, istream) signals (not_possible(string))
                := stream$encode
            write_image: proctype (istream, istream) signals (not_possible(string))
                := istream$encode
            write_text(stream$primary_output(), f)
                except when not_possible (*): count := count + 1 end
            write_image(f, f) except when not_possible (*): count := count + 1 end
            int$encode(24, f)
            istream$close(f)
            f := istream$open(path, "read")
            read: proctype (istream) returns (action) signals (end_of_file, not_possible(string))
                := action$decode
            read(f) except when not_possible (*): count := count + 1 end
            source$decode(f) except when not_possible (*): count := count + 1 end
            read_text: proctype (istream) returns (stream) signals (end_of_file, not_possible(string))
                := stream$decode
            read_image: proctype (istream) returns (istream) signals (end_of_file, not_possible(string))
                := istream$decode
            read_text(f) except when not_possible (*): count := count + 1 end
            read_image(f) except when not_possible (*): count := count + 1 end
            if count ~= 6 cor int$decode(f) ~= 24 then return (1) end
            istream$close(f)
            return (0)
        end start_up
    "#;
    let (_, output) = run_with(program, &[], "");
    assert_eq!(super::stdout_and_exit_code(output).1, Some(0));
}

#[test]
fn image_recursion_is_bounded_and_zero_byte_elements_still_have_boundaries() {
    let program = r#"
        node = cluster is cycle, chain, encode, decode
            rep = array[node]
            chain = proc (depth: int) returns (node)
                n: node := up(rep$new())
                for i: int in int$from_to(2, depth) do
                    n := up(rep$[n])
                end
                return (n)
            end chain
            cycle = proc () returns (cvt)
                a: rep := rep$new()
                rep$addh(a, up(a))
                return (a)
            end cycle
            encode = proc (n: cvt, f: istream) signals (not_possible(string))
                rep$encode(n, f) resignal not_possible
            end encode
            decode = proc (f: istream) returns (cvt) signals (end_of_file, not_possible(string))
                return (rep$decode(f)) resignal end_of_file, not_possible
            end decode
        end node

        unit = cluster is make, encode, decode
            rep = null
            make = proc () returns (cvt) return (nil) end make
            encode = proc (u: cvt, f: istream) signals (not_possible(string)) end encode
            decode = proc (f: istream) returns (cvt) signals (end_of_file, not_possible(string))
                return (nil)
            end decode
        end unit

        start_up = proc () returns (int)
            path: file_name := file_name$parse("units.img")
            f: istream := istream$open(path, "write")
            node$encode(node$cycle(), f)
                except when not_possible (*): istream$reset(f) end
            node$encode(node$chain(1024), f)
            array[unit]$encode(array[unit]$[unit$make(), unit$make()], f)
            istream$close(f)
            f := istream$open(path, "read")
            node$decode(f)
            a: array[unit] := array[unit]$decode(f)
            if ~istream$empty(f) then return (1) end
            istream$close(f)
            return (array[unit]$size(a))
        end start_up
    "#;
    let (_, output) = run_with(program, &[], "");
    assert_eq!(super::stdout_and_exit_code(output).1, Some(2));
}

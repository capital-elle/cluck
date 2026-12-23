use std::fs;
use std::process::Command;

use super::{build_and_run, common, stdout_and_exit_code};

#[test]
fn date_fields_survive_indirect_calls_and_boxing() {
    let program = r#"
        check = proc [t: type] (x, y: t) returns (bool)
            where t has equal: proctype (t, t) returns (bool)
            return (x = y)
        end check

        start_up = proc () returns (int)
            original: date := date$create_with_tz(1, 7, 2026, 13, 25, 34, "Europe/London")
            dates: array[date] := array[date]$[original]
            boxed: any := dates[1]
            a: date := force[date](boxed)
            split: proctype (date) returns (int,int,int,int,int,int,string) := date$get_all_with_tz
            d, m, y, h, mi, s: int, tz: string := split(a)
            b: date := date$create_with_tz(d, m, y, h, mi, s, tz)
            if ~check[date](a, b) cor ~date$similar(a, date$copy(b)) then return (1) end
            day: any, month, year, hour, minute, second: int, name: any := date$get_all_with_tz(b)
            if force[int](day) ~= 1 cor force[string](name) ~= tz then return (2) end
            if a.utc_offset ~= 3600 cor a.tz ~= "Europe/London" then return (3) end
            if a.day ~= d cor a.month ~= m cor a.year ~= y cor
               a.hour ~= h cor a.minute ~= mi cor a.second ~= s then return (7) end
            utc: date := date$to_utc(a)
            if a = utc cor ~date$same_instant(a, utc) then return (4) end
            if a < utc cor a > utc cor a <= utc cor a >= utc then return (5) end
            d, m, y, h, mi, s := date$get_all(utc)
            if h ~= 12 cor mi ~= 25 cor s ~= 34 then return (6) end
            date$get_all(a)
            stream$putl(stream$primary_output(), date$unparse_date(a) || " " || date$unparse_time(utc))
            return (0)
        end start_up
    "#;
    assert_eq!(
        build_and_run(program),
        ("1 July 2026 12:25:34\n".into(), Some(0))
    );
}

#[test]
fn local_clocks_and_file_dates_keep_the_second_repeated_hour() {
    let zone = include_str!("../../src/codegen/test_inputs/good/date_fields.clu");
    let program = r#"
        start_up = proc () returns (int)
            clock = now
            if clock().tz ~= "Europe/London" cor zone() ~= "UTC" then return (1) end
            first: date := date$create(25, 10, 2026, 1, 30, 0)
            second: date := date$create_with_tz(25, 10, 2026, 1, 30, 0, "UTC")
            f: stream := stream$open(file_name$parse("stamp.txt"), "write")
            stream$putl(f, "test")
            f.date := second
            stream$close(f)
            f := stream$open(file_name$parse("stamp.txt"), "read")
            local: date := f.date
            if local.tz ~= first.tz cor local.hour ~= first.hour then return (2) end
            if local <= first cor local.utc_offset ~= 0 then return (3) end
            if date$to_utc(local) ~= second then return (4) end
            if ~date$is_ambiguous(local) cor first.fold ~= 0 cor local.fold ~= 1 then return (6) end
            if date$later(first) ~= local cor date$earlier(local) ~= first then return (7) end
            d, m, y, h, mi, s: int, tz: string, fold: int := date$get_all_with_fold(local)
            if date$create_with_fold(d, m, y, h, mi, s, tz, fold) ~= local then return (8) end
            if date$create_with_tz(d, m, y, h, mi, s, tz) ~= first then return (9) end
            stream$close(f)
            stream$get_date(f) except when not_possible (why: string): return (0) end
            return (5)
        end start_up
    "#;
    let directory = tempfile::tempdir().unwrap();
    let dir = directory.path();
    fs::write(dir.join("main.clu"), [zone, program].concat()).unwrap();
    let out = Command::new(common::build_in(dir, &["main.clu"], &[]))
        .current_dir(dir)
        .env("TZ", "Europe/London")
        .output()
        .unwrap();
    assert_eq!(stdout_and_exit_code(out).1, Some(0));
}

#[test]
fn explicit_fold_round_trips_through_a_procedure_value() {
    let program = r#"
        start_up = proc () returns (int)
            london = "Europe/London"
            split: proctype (date) returns (int,int,int,int,int,int,string,int) :=
                date$get_all_with_fold
            second: date := date$create_with_fold(25, 10, 2026, 1, 30, 0, london, 1)
            d, m, y, h, mi, s: int, tz: string, fold: int := split(second)
            if fold ~= 1 cor tz ~= london cor second.utc_offset ~= 0 then return (1) end
            if date$create_with_fold(d, m, y, h, mi, s, tz, fold) ~= second then return (2) end
            first: date := date$create_with_fold(d, m, y, h, mi, s, tz, 0)
            if first.utc_offset ~= 3600 cor first >= second then return (3) end
            if date$later(second) ~= second cor date$earlier(first) ~= first then return (4) end
            utc: date := date$to_utc(second)
            if utc.fold ~= 0 cor date$is_ambiguous(utc) then return (5) end
            if date$convert_to_tz(utc, london).fold ~= 1 then return (6) end
            return (0)
        end start_up
    "#;
    assert_eq!(build_and_run(program).1, Some(0));
}

#[test]
fn date_errors_reach_the_right_handlers() {
    let program = r#"
        start_up = proc () returns (int)
            count: int := 0
            date$create_with_tz(29, 3, 2026, 1, 30, 0, "Europe/London")
                except when bad_format: count := count + 1 end
            date$create(31, 4, 2026, 0, 0, 0)
                except when bad_format: count := count + 1 end
            date$create_with_tz(1, 1, 2000, 0, 0, 0, "Nowhere/Here")
                except when unknown_tz: count := count + 1 end
            early: date := date$create_with_tz(1, 1, 1, 0, 0, 0, "+01:00")
            convert: proctype (date, string) returns (date) signals (unknown_tz, overflow) :=
                date$convert_to_tz
            convert(early, "../UTC") except when unknown_tz: count := count + 1 end
            convert(early, "UTC") except when overflow: count := count + 1 end
            date$to_utc(early) except when overflow: count := count + 1 end
            date$create_with_fold(25, 10, 2026, 1, 30, 0, "Europe/London", -1)
                except when bad_format: count := count + 1 end
            date$create_with_fold(25, 10, 2026, 1, 30, 0, "Europe/London", 2)
                except when bad_format: count := count + 1 end
            date$create_with_fold(29, 3, 2026, 1, 30, 0, "Europe/London", 1)
                except when bad_format: count := count + 1 end
            date$create_with_fold(25, 10, 2026, 1, 30, 0, "Nowhere/Here", 0)
                except when unknown_tz: count := count + 1 end
            return (count)
        end start_up
    "#;
    assert_eq!(build_and_run(program).1, Some(10));
}

#[test]
fn user_procedures_can_shadow_the_extended_clock() {
    let program = r#"
        now_utc = proc () returns (int) return (42) end now_utc
        start_up = proc () returns (int)
            f = now_utc
            return (f())
        end start_up
    "#;
    assert_eq!(build_and_run(program).1, Some(42));
}

#[test]
fn signature_constants_see_user_clocks_in_either_file_order() {
    let directory = tempfile::tempdir().unwrap();
    let dir = directory.path();
    let main = r#"
        flag = cluster [b: bool] is make, get
            rep = bool
            make = proc () returns (cvt) return (b) end make
            get = proc (x: cvt) returns (bool) return (x) end get
        end flag
        use = proc (x: flag[now = tock]) returns (int)
            if flag[now = tock]$get(x) then return (1) end
            return (42)
        end use
        start_up = proc () returns (int)
            read_clock: proctype () returns (int) := now
            if read_clock() ~= 42 cor now() ~= 42 then return (2) end
            return (use(flag[now = tock]$make()))
        end start_up
    "#;
    let defs = r#"
        tock = proc () returns (int) return (1) end tock
        now = proc () returns (int) return (42) end now
    "#;
    fs::write(dir.join("main.clu"), main).unwrap();
    fs::write(dir.join("defs.clu"), defs).unwrap();
    for files in [["main.clu", "defs.clu"], ["defs.clu", "main.clu"]] {
        let out = Command::new(common::build_in(dir, &files, &[]))
            .output()
            .unwrap();
        assert_eq!(stdout_and_exit_code(out).1, Some(42));
    }
}

#[test]
fn local_clock_respects_the_environment_and_copied_zone_files() {
    let directory = tempfile::tempdir().unwrap();
    let dir = directory.path();
    fs::write(
        dir.join("main.clu"),
        r#"
        start_up = proc ()
            d: date := date$create(1, 7, 2026, 12, 0, 0)
            stream$putl(stream$primary_output(), d.tz || " " || date$unparse_time(date$to_utc(d)))
        end start_up
    "#,
    )
    .unwrap();
    let executable = common::build_in(dir, &["main.clu"], &[]);
    let copy = dir.join("localtime");
    let tzdir = std::env::var_os("TZDIR")
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "/usr/share/zoneinfo".into());
    fs::copy(std::path::Path::new(&tzdir).join("Europe/London"), &copy).unwrap();
    let mac = dir.join("zoneinfo.default/Europe/London");
    fs::create_dir_all(mac.parent().unwrap()).unwrap();
    fs::copy(&copy, &mac).unwrap();
    let link = dir.join("symlink");
    std::os::unix::fs::symlink(&mac, &link).unwrap();
    for (zone, expected) in [
        ("UTC", "UTC 12:00:00\n"),
        ("Europe/London", "Europe/London 11:00:00\n"),
        (copy.to_str().unwrap(), "+01:00 11:00:00\n"),
        (link.to_str().unwrap(), "Europe/London 11:00:00\n"),
        ("EST5EDT,M3.2.0/2,M11.1.0/2", "-04:00 16:00:00\n"),
        ("JST-9", "+09:00 03:00:00\n"),
    ] {
        let out = Command::new(&executable).env("TZ", zone).output().unwrap();
        assert_eq!(
            stdout_and_exit_code(out),
            (expected.into(), Some(0)),
            "{zone}"
        );
    }
    let out = Command::new(&executable)
        .env("TZ", "not_a_zone")
        .output()
        .unwrap();
    assert!(!out.status.success());
}

#[test]
fn posix_rules_also_reject_skipped_times_and_choose_the_first_repeated_hour() {
    let directory = tempfile::tempdir().unwrap();
    let dir = directory.path();
    fs::write(
        dir.join("main.clu"),
        r#"
        start_up = proc () returns (int)
            early: date := date$create(1, 11, 2026, 1, 30, 0)
            if date$to_utc(early).hour ~= 5 then return (1) end
            if early.tz ~= "-04:00" cor date$is_ambiguous(early) then return (3) end
            d, m, y, h, mi, s: int, tz: string, fold: int := date$get_all_with_fold(early)
            if fold ~= 0 cor date$create_with_fold(d, m, y, h, mi, s, tz, fold) ~= early
                then return (4) end
            date$create(8, 3, 2026, 2, 30, 0)
                except when bad_format: return (0) end
            return (2)
        end start_up
    "#,
    )
    .unwrap();
    let out = Command::new(common::build_in(dir, &["main.clu"], &[]))
        .env("TZ", "EST5EDT,M3.2.0/2,M11.1.0/2")
        .output()
        .unwrap();
    assert_eq!(stdout_and_exit_code(out).1, Some(0));
}

#[test]
fn an_equate_keeps_the_clock_it_captured_before_shadowing() {
    let directory = tempfile::tempdir().unwrap();
    let dir = directory.path();
    fs::write(dir.join("first.equ"), "saved = now_utc\n").unwrap();
    fs::write(dir.join("second.equ"), "now_utc = 42\n").unwrap();
    fs::write(
        dir.join("main.clu"),
        r#"start_up = proc () returns (int)
            if saved().tz ~= "UTC" then return (1) end
            return (now_utc)
        end start_up"#,
    )
    .unwrap();
    let files = ["first.equ", "second.equ", "main.clu"];
    let out = Command::new(common::build_in(dir, &files, &[]))
        .output()
        .unwrap();
    assert_eq!(stdout_and_exit_code(out).1, Some(42));
}

//! Own variables, which keep their values between calls.

use super::build_and_run;

#[test]
fn own_variables_keep_their_values_between_calls() {
    let (stdout, code) = build_and_run(
        "divmod = proc (a, b: int) returns (int, int)
             return (a / b, a // b)
         end divmod

         next_id = proc (out: stream, prefix: string)
             own count: int := 0
             own label: string := prefix
             own q, r: int := divmod(17, 5)
             count := count + 1
             stream$puts(out, label)
             stream$puts(out, int$unparse(count * 100 + q * 10 + r))
             stream$puts(out, \" \")
         end next_id

         start_up = proc () returns (int)
             out: stream := stream$primary_output()
             next_id(out, \"a\")
             next_id(out, \"b\")
             next_id(out, \"c\")
             stream$putl(out, \"\")
             return (0)
         end start_up\n",
    );
    assert_eq!(stdout, "a132 a232 a332 \n");
    assert_eq!(code, Some(0));
}

#[test]
fn the_collector_keeps_objects_that_only_own_variables_refer_to() {
    // The string is allocated at run time, so only the own variable refers to it once the first
    // call returns. If the collector didn't scan own variables, the loop's garbage would reuse
    // its memory. The junk strings have as many digits as the saved one, so they come from the
    // same size class.
    let (stdout, code) = build_and_run(
        "saved = proc () returns (string)
             own s: string := int$unparse(123456789)
             return (s)
         end saved

         start_up = proc () returns (int)
             out: stream := stream$primary_output()
             saved()
             i: int := 0
             while i < 300000 do
                 junk: string := int$unparse(i + 100000000)
                 i := i + 1
             end
             stream$putl(out, saved())
             return (0)
         end start_up\n",
    );
    assert_eq!(stdout, "123456789\n");
    assert_eq!(code, Some(0));
}

#[test]
fn a_failed_initializer_leaves_only_completed_own_assignments_visible() {
    let result = build_and_run(
        r#"read = proc(text: string) returns (int)
            own calls: int := 0
            own value: int := int$parse(text)
            calls := calls + 1
            return (value)
                except when failure (s: string):
                    stream$putl(stream$primary_output(), s)
                    value := 40
                    return (calls)
                end
        end read
        start_up = proc() returns (int)
            read("bad") except when failure (*): end
            return (read("7") + read("9") + 1)
        end start_up"#,
    );
    assert_eq!(result, ("uninitialized variable\n".into(), Some(42)));
}

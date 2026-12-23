//! Real arithmetic and conversions.

use super::build_and_run;

#[test]
fn real_operations_convert_and_split_reals() {
    let (stdout, code) = build_and_run(
        "start_up = proc () returns (int)
             out: stream := stream$primary_output()
             stream$putl(out, int$unparse(real$exponent(1.0e23)))
             stream$putl(out, real$unparse(real$mantissa(real$minus(250.0))))
             stream$putl(out, int$unparse(real$r2i(real$power(2.0, 0.5))))
             stream$putl(out, int$unparse(real$trunc(real$div(-7.0, 2.0))))
             stream$putl(out, real$unparse(real$i2r(-3)))
             return (0)
         end start_up\n",
    );
    // The real nearest 1e23 is a little below it, so its exponent is 22.
    assert_eq!(stdout, "22\n-2.5\n1\n-3\n-3.\n");
    assert_eq!(code, Some(0));
}

#[test]
fn negative_zero_is_written_as_zero() {
    let (stdout, code) = build_and_run(
        "start_up = proc () returns (int)
             out: stream := stream$primary_output()
             stream$putl(out, real$unparse(real$minus(0.0)))
             stream$putl(out, real$unparse(-0.0))
             stream$putl(out, real$unparse(-1.0 * 0.0))
             stream$putl(out, real$unparse(real$parse(\"-0.0\")))
             return (0)
         end start_up\n",
    );
    assert_eq!(stdout, "0.\n0.\n0.\n0.\n");
    assert_eq!(code, Some(0));
}

#[test]
fn real_forms_return_strings_and_signal_width_errors() {
    let (stdout, code) = build_and_run(
        r#"start_up = proc () returns (int)
            fixed = f_form
            out: stream := stream$primary_output()
            stream$putl(out, e_form(9.96, 1, 1))
            stream$putl(out, f_form(-0.5, 0, 2))
            stream$putl(out, g_form(100.0, 2, 4))

            fmt: proctype (real, int, int) returns (string)
                signals (insufficient_field_width, illegal_field_width) := fixed
            stream$putl(out, fmt(9.99, 1, 1))
                except when insufficient_field_width: stream$putl(out, "too small") end
            stream$putl(out, g_form(1.0, 0, 0))
                except when illegal_field_width: stream$putl(out, "illegal") end
            return (0)
        end start_up"#,
    );
    assert_eq!(stdout, "1.0e+001\n-.50\n1e+002\ntoo small\nillegal\n");
    assert_eq!(code, Some(0));
}

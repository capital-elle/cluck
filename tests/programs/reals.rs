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

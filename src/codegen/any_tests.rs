//! Run conversions to `any` whose boxes can't all be allocated.

use std::cell::Cell;

use inkwell::context::Context;

use crate::codegen::outcome::{FAILURE, FIRST_SIGNAL, NORMAL};
use crate::codegen::{CodeGen, CodeGenContext};
use crate::testing::utils::{analyze_str, jit_engine, proc0};

#[repr(C)]
struct Any {
    typ: *const u8,
    value: u64,
}

thread_local! {
    /// How many more boxes can be made before every later one fails.
    static BOXES_LEFT: Cell<usize> = const { Cell::new(0) };
}

#[repr(C)]
struct Message {
    size: i64,
    bytes: [u8; 13],
}

static OUT_OF_MEMORY: Message = Message {
    size: 13,
    bytes: *b"out of memory",
};

unsafe extern "C" fn box_any(out: *mut u64, typ: *const u8, value: u64) -> u32 {
    let Some(left) = BOXES_LEFT.get().checked_sub(1) else {
        unsafe { *out = std::ptr::addr_of!(OUT_OF_MEMORY) as u64 };
        return FAILURE as u32;
    };
    BOXES_LEFT.set(left);
    // Nothing frees a box, as in a program that never collects.
    unsafe { *out = Box::into_raw(Box::new(Any { typ, value })) as u64 };
    NORMAL as u32
}

unsafe extern "C" fn force(out: *mut u64, target: *const u8, any: u64) -> u32 {
    let any = unsafe { &*(any as *const Any) };
    if any.typ != target {
        return FIRST_SIGNAL as u32;
    }
    unsafe { *out = any.value };
    NORMAL as u32
}

unsafe extern "C" fn no_record(_: *mut u64, _: i64, _: u8) -> u32 {
    unreachable!("a field's conversion fails before the record is allocated")
}

static INT: [u8; 2] = [8, 0];

/// The result of the procedure `run` when only `limit` boxes can be made.
fn run(src: &str, limit: usize) -> u64 {
    BOXES_LEFT.set(limit);
    let llvm = Context::create();
    let context = CodeGenContext::new(&llvm, "any", &crate::back_end::setup_target());
    let module = analyze_str(src).0.expect("source should analyze");
    module.codegen(&context).expect("source should compile");
    let engine = jit_engine(&context.module);
    for (name, address) in [
        ("CLU_RT_box_any", box_any as *const () as usize),
        ("CLU_RT_force", force as *const () as usize),
        (
            "CLU_RT_record_constructor_new",
            no_record as *const () as usize,
        ),
    ] {
        if let Some(function) = context.module.get_function(name) {
            engine.add_global_mapping(&function, address);
        }
    }
    let int = context.module.get_global("CLU_RT_type_int").unwrap();
    engine.add_global_mapping(&int.as_pointer_value(), INT.as_ptr() as usize);
    // SAFETY: every test's `run` takes no arguments and returns one int.
    let result = unsafe { proc0(&engine, "run")() };
    result
}

#[test]
fn a_later_expressions_exception_comes_before_running_out_of_memory() {
    for statement in [
        "take(1, late())",
        "x, n := 1, late()",
        "r: pair := pair${a: 1, b: late()}",
        "for in items(1, late()) do end",
        "returned()",
        "signalled()",
        "h, n := holder$make()",
        "holder$nested()",
        "holder$field()",
    ] {
        let src = format!(
            "pair = record[a: any, b: int]
             holder = cluster is make, nested, field
                 rep = any
                 % A cvt result is converted as the return passes it back.
                 make = proc () returns (cvt, int) signals (later)
                     return (1, late()) resignal later
                 end make
                 % The 3 is boxed for the rep, and the holder again for the argument.
                 nested = proc () signals (later)
                     take(up(3), late()) resignal later
                 end nested
                 field = proc () signals (later)
                     r: record[a: holder, b: int] :=
                         record[a: holder, b: int]${{a: up(3), b: late()}}
                         resignal later
                 end field
             end holder
             late = proc () returns (int) signals (later)
                 signal later
             end late
             take = proc (x: any, n: int) end take
             items = iter (x: any, n: int) end items
             returned = proc () returns (any, int) signals (later)
                 return (1, late()) resignal later
             end returned
             signalled = proc () signals (bad(any, int), later)
                 signal bad(1, late()) resignal later
             end signalled
             attempt = proc () signals (later)
                 x: any
                 n: int
                 h: holder
                 {statement} resignal later
             end attempt
             run = proc () returns (int)
                 attempt()
                     except when later: return (1)
                            when failure (*): return (2) end
                 return (0)
             end run"
        );
        assert_eq!(run(&src, 0), 1, "{statement}");
    }
}

#[test]
fn variables_keep_their_values_when_a_later_conversion_fails() {
    for statement in [
        "x, y := 3, 4",
        "x, y := both()",
        "for x, y in items() do ran := 100 end",
    ] {
        let src = format!(
            "both = proc () returns (int, int)
                 return (3, 4)
             end both
             items = iter () yields (int, int)
                 yield (3, 4)
             end items
             run = proc () returns (int)
                 x: any := 1
                 y: any := 2
                 ran: int := 0
                 {statement}
                     except when failure (*):
                         return (force[int](x) * 10 + force[int](y) + ran)
                     end
                 return (ran)
             end run"
        );
        // The first two boxes hold 1 and 2, and the third holds 3.
        assert_eq!(run(&src, 3), 12, "{statement}");
    }
}

#[test]
fn a_failed_conversion_leaves_new_variables_unset() {
    let src = "both = proc () returns (int, int)
             return (3, 4)
         end both
         run = proc () returns (int)
             x, y: any := both()
                 except when failure (*): end
             return (force[int](x))
                 except when failure (*): return (5) end
         end run";
    assert_eq!(run(src, 1), 5);
    assert_eq!(run(src, 2), 3);
}

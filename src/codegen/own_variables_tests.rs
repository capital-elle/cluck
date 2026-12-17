//! Run routines with own variables several times, since the IR snapshots can't show what a later
//! call sees.
//!
//! Each test starts a new JIT, so its own variables start out uninitialized.

use super::proc_symbol;
use crate::testing::utils::{proc0, proc1, string_bytes, with_jit, TEST_SLOTS};

#[test]
fn own_variables_keep_their_values_and_initialize_once() {
    let src = "\
divmod = proc (a: int, b: int) returns (int, int)
    return (a / b, a // b)
end divmod

counter = proc (step: int) returns (int)
    own n: int := step
    own calls: int := 0
    own q, r: int := divmod(n, 3)
    calls := calls + 1
    n := n + step
    return (n * 1000 + calls * 100 + q * 10 + r)
end counter";
    with_jit(src, |engine| {
        // SAFETY: counter takes one CLU int (i64) and returns one.
        let counter = unsafe { proc1::<i64>(engine, "counter") };
        // The first call initializes n to 5, and q, r to divmod(5, 3). Later calls with a
        // different step don't initialize them again.
        assert_eq!(counter(5), 10_112);
        assert_eq!(counter(1), 11_212);
        assert_eq!(counter(2), 13_312);
    });
}

#[test]
fn recursive_calls_share_own_variables() {
    let src = "\
depth = proc (k: int) returns (int)
    own calls: int := 0
    calls := calls + 1
    if k > 0 then
        depth(k - 1)
    end
    return (calls)
end depth";
    with_jit(src, |engine| {
        // SAFETY: depth takes one CLU int (i64) and returns one.
        let depth = unsafe { proc1::<i64>(engine, "depth") };
        assert_eq!(depth(3), 4);
        assert_eq!(depth(0), 5);
    });
}

#[test]
fn a_call_during_initialization_skips_the_initializers() {
    // Like the own_init pattern in §13.5, setup runs inside p's initialization and calls p. If
    // the inner call started the initialization again, it would recurse forever. setup's result
    // grows each time it runs, so a second run would change p's result.
    let src = "\
p = proc (inner: bool) returns (int)
    own x: int := setup()
    own y: int := x + 1
    if inner then
        return (0)
    end
    return (x * 10 + y)
end p

setup = proc () returns (int)
    own calls: int := 0
    calls := calls + 1
    return (p(true) + 4 + calls)
end setup";
    with_jit(src, |engine| {
        // SAFETY: p takes one CLU bool (i1, passed as a byte) and returns one int.
        let p = unsafe { proc1::<bool>(engine, "p") };
        assert_eq!(p(false), 56);
        assert_eq!(p(false), 56);
    });
}

#[test]
fn a_failed_initialization_is_not_retried() {
    // fails_first signals failure on its first call only.
    let src = "\
fails_first = proc () returns (int)
    own calls: int := 0
    calls := calls + 1
    if calls > 1 then
        return (calls)
    end
end fails_first

p = proc () returns (int)
    own a: int := 7
    own b: int := fails_first()
    return (a)
end p";
    with_jit(src, |engine| {
        // SAFETY: p takes no arguments and returns one int, so its buffer needs one slot.
        let p = unsafe {
            engine
                .get_function::<unsafe extern "C" fn(*mut u64) -> u32>(&proc_symbol("p"))
                .expect("p should be defined")
        };
        let mut slots = [0; TEST_SLOTS];
        assert_eq!(unsafe { p.call(slots.as_mut_ptr()) }, 1, "p should fail");
        // SAFETY: a failure leaves its message, a string literal in the JIT, in slot 0.
        assert_eq!(unsafe { string_bytes(slots[0]) }, b"no return values");

        // The second call keeps a's value and doesn't call fails_first again, so the next call
        // to fails_first is its second.
        assert_eq!(unsafe { p.call(slots.as_mut_ptr()) }, 0, "p should return");
        assert_eq!(slots[0], 7);
        // SAFETY: fails_first takes no arguments and returns one int.
        assert_eq!(unsafe { proc0(engine, "fails_first")() }, 2);
    });
}

/// own_init assigns base and counts its own calls, so a second initialization would change count.
const TALLY: &str = "\
tally = cluster is bump, total
    rep = int
    own count: int := own_init()
    own base: int
    bump = proc (n: int) returns (int)
        count := count + n
        return (count)
    end bump
    total = proc () returns (int)
        own first: int := count + base
        return (count * 100 + first)
    end total
    own_init = proc () returns (int)
        own calls: int := 0
        calls := calls + 1
        base := 5
        return (calls * 10)
    end own_init
end tally";

#[test]
fn a_clusters_own_variables_are_shared_and_initialized_once() {
    with_jit(TALLY, |engine| {
        // SAFETY: bump takes one CLU int (i64) and returns one, and total returns one int.
        let bump = unsafe { proc1::<i64>(engine, "tally$bump") };
        let total = unsafe { proc0(engine, "tally$total") };
        assert_eq!(bump(1), 11);
        assert_eq!(total(), 1116);
        assert_eq!(bump(1), 12);
    });
}

#[test]
fn a_clusters_own_variables_are_initialized_before_its_routines() {
    with_jit(TALLY, |engine| {
        // SAFETY: total takes no arguments and returns one int.
        let total = unsafe { proc0(engine, "tally$total") };
        assert_eq!(total(), 1015);
    });
}

#[test]
fn an_exception_in_a_clusters_initializer_is_a_failure_of_the_first_routine() {
    // get lists e, but an exception from the cluster's initializer is unhandled in get (§13.5).
    let src = "\
box = cluster is get, peek
    rep = int
    own x: int := boom()
    get = proc () returns (int) signals (e)
        return (x)
    end get
    peek = proc () returns (int)
        return (7)
    end peek
    boom = proc () returns (int) signals (e)
        signal e
    end boom
end box";
    with_jit(src, |engine| {
        // SAFETY: get takes no arguments and returns one int.
        let get = unsafe {
            engine
                .get_function::<unsafe extern "C" fn(*mut u64) -> u32>(&proc_symbol("box$get"))
                .expect("box$get should be defined")
        };
        let mut slots = [0; TEST_SLOTS];
        assert_eq!(
            unsafe { get.call(slots.as_mut_ptr()) },
            1,
            "get should fail"
        );
        // SAFETY: a failure leaves its message, a string literal in the JIT, in slot 0.
        assert_eq!(unsafe { string_bytes(slots[0]) }, b"unhandled exception: e");
        // The failed initialization isn't retried, so peek runs its body.
        // SAFETY: peek takes no arguments and returns one int.
        assert_eq!(unsafe { proc0(engine, "box$peek")() }, 7);
    });
}

#[test]
fn a_call_from_a_clusters_initializer_skips_the_routines_initializers() {
    // The recursive get(2) sees first unset and supplies seed. Only get(10) initializes first.
    let src = "\
box = cluster is get
    rep = int
    own seed: int := get(2)
    get = proc (n: int) returns (int)
        own first: int := n
        value: int := first
            except when failure (*): return (32) end
        return (value + seed)
    end get
end box";
    with_jit(src, |engine| {
        // SAFETY: get takes one CLU int (i64) and returns one.
        let get = unsafe { proc1::<i64>(engine, "box$get") };
        assert_eq!(get(10), 42);
        assert_eq!(get(3), 42);
    });
}

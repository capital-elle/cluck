# Dates and Time Zones (Implementation Notes)

Programmer-facing documentation for Cluck's `date` type, clock procedures, time-zone rules,
daylight-saving folds, and file-time operations lives in
[`../clu_docs/library/dates.md`](../clu_docs/library/dates.md). This note records only the
compiler and `libcluck` runtime implementation details.

## Representation and Garbage Collection

`cluck::RuntimeDate` (`runtime/src/date_internal.h`) is allocated with `GC_MALLOC` (scanned memory)
because it holds a pointer to a GC-managed `RuntimeString`. Each instance stores a 128-bit signed
UTC instant in seconds (`__int128`), a 64-bit `year`, integer calendar and clock fields, the signed
UTC `offset` in seconds, `other_offset`, and `RuntimeString *zone`.

`other_offset` equals `offset` unless the wall-clock time occurs twice in a named IANA zone, in
which case `project` (`runtime/src/timezone.cpp`) records the companion occurrence's offset. That
lets `date$is_ambiguous` (`offset != other_offset`), `date$get_fold` (`offset < other_offset`),
`date$earlier`, and `date$later` operate directly on the `RuntimeDate` without reloading zone
rules. When switching occurrences, `earlier` and `later` copy the `RuntimeDate`, swap `offset` and
`other_offset`, and adjust `instant` by `offset - other_offset`. For unambiguous dates or dates
already on the requested side, they return the original handle unchanged.

Normalized zone identifiers are interned once per process in `intern_zone_name`
(`runtime/src/timezone.cpp`). The intern table uses a static array of hash buckets pointing to
`GC_MALLOC` chain entries, each referencing a pointer-free `RuntimeString` (`GC_MALLOC_ATOMIC`).
Because the collector scans the static bucket array and chain nodes, interned zone strings remain
live for the process and `date$equal` compares zone names by pointer identity.

## CCTZ Integration and Exception Boundary

`libcluck` embeds Google's CCTZ library from source via CMake and bundles it statically into
`libcluck.a` alongside bdwgc. On macOS, `cluck link` and `cluck build` pass
`-framework CoreFoundation` automatically because CCTZ references CoreFoundation symbols.

Every runtime entry point that touches CCTZ runs inside `guarded(...)` (`runtime/src/timezone.cpp`)
so C++ exceptions never cross the C ABI boundary. `std::bad_alloc` maps to
`failure("out of memory")`, and any other exception maps to `failure("cannot resolve time zone")`.

## Large-Year Cycle Folding

Gregorian calendar structure and the recurring POSIX rules at the end of IANA tzif files repeat
every 400 years (`146,097` days). Years from `2800` onward are folded into `[2400, 2800)` for CCTZ
lookups, keeping timestamps inside host `time_t` while preserving the full positive 64-bit CLU
`int` year range (`1..9,223,372,036,854,775,807`).

## Zone Lookups and Local Time

Named zone lookups validate the identifier syntax and check with `stat` that a regular file
exists under `TZDIR` (when set and non-empty) or `/usr/share/zoneinfo` before calling
`cctz::load_time_zone`. For a name that hasn't been interned yet, `exact_zone_name` also checks
each component against the directory entries. This preserves installed aliases and rejects
incorrect capitalization even on case-insensitive filesystems.

Local zone resolution never mutates `TZ`. It parses `TZ` (or `/etc/localtime` when unset), resolves
symlinks via `realpath`, and tries `named_zone` on the suffix under `/zoneinfo/` or
`/zoneinfo.default/`. If no name qualifies, including when the suffix starts with `posix/` or
`right/`, CCTZ tries the absolute path directly. CCTZ rejects files with leap-second records.
Only POSIX `TZ` rules use libc (`tzset`, `mktime` probed with both `tm_isdst = 0` and `1`, and
`localtime_r`). Direct file loads, slashless aliases, and POSIX rules all leave `Zone::name`
empty, so `project` stores a normalized fixed offset.

## File Timestamps

`runtime/src/stream.cpp` bridges `stream$get_date` and `stream$set_date` through
`cluck::local_date` and `cluck::file_time`. `cluck::file_time` checks host `time_t` bounds before
`stream$set_date` flushes writable streams, calls `futimens` with `UTIME_OMIT` for access time, and
calls `fstat` to detect silent filesystem clamping. On a mismatch, the runtime attempts a best-effort
`futimens` restore of the prior `st_mtim` / `st_mtimespec` before signaling `not_possible`. On
`"append"` open, an `EPERM` from setting only `mtime` falls back to `futimens(fd, nullptr)` to
support files owned by another user.

## Compiler Wiring

`src/semantic/builtins/dates.rs` lists the operations of `date` and the runtime symbols for
`now` and `now_utc`. `src/semantic/library.rs` registers both clocks as runtime procedures.
A top-level definition or an equate file can shadow either name. `Library::for_modules` scans
all modules before resolving equates and signatures, so source file order does not affect the choice.

`src/semantic/builtins/streams.rs` lists `get_date` and `set_date` for both `stream` and
`istream`. Its `IMAGE_OPS` table also supplies `date$encode` and `date$decode`. The C-linkage
entry points are declared in `runtime/src/date.h`, `runtime/src/stream.h` and `runtime/src/istream.h`.
Component-selection shorthand such as `d.day`, `d.tz`, `d.utc_offset`, `d.fold`, and `f.date`
resolves automatically through `get_<name>` and `set_<name>` in `src/semantic/analyzer.rs`.

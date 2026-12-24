# Dates and Time Zones

A `date` is an immutable value representing an instant in a time zone. Call `now()` to read the
local clock or `now_utc()` to read it in UTC. To display **one clock reading** in both zones,
call `now()` once and pass the result to `date$to_utc`.

[Standard operations](#standard-operations) · [Cluck extensions](#cluck-extensions) ·
[Manual and PCLU differences](#the-1979-manual-pclu-and-cluck) · [Zone names](#explicit-zone-strings) ·
[Repeated times](#fall-back-folds) · [Comparisons](#equality-and-ordering) ·
[Signals](#signals-and-failures) · [File times](#dates-and-file-times)

```clu
start_up = proc ()
    out: stream := stream$primary_output()

    local_now: date := now()
    utc_now: date := date$to_utc(local_now)
    stream$putl(out, "Local  " || date$unparse(local_now) || " (" || local_now.tz || ")")
    stream$putl(out, "UTC    " || date$unparse(utc_now) || " (" || utc_now.tz || ")")

    launch: date := date$create_with_tz(1, 7, 2026, 13, 25, 34, "Europe/London")
    in_tokyo: date := date$convert_to_tz(launch, "Asia/Tokyo")
    stream$putl(out, "London " || date$unparse(launch) || " offset " || int$unparse(launch.utc_offset))
    stream$putl(out, "Tokyo  " || date$unparse(in_tokyo) || " offset " || int$unparse(in_tokyo.utc_offset))
end start_up
```

## The 1979 Manual, PCLU, and Cluck

The [1979 *CLU Reference Manual*](../clu_reference_manual.pdf) defines the immutable `date` type
in Appendix III.9, `now` in III.8, and storage-file modification times in III.4. String and
terminal streams have no modification dates (III.5 and III.7). The manual lists field ranges
and gives an example of formatted output. It leaves time zones, daylight saving transitions,
month lengths, and single-digit day padding unspecified.

Portable CLU (PCLU) stores six integers. Its `now` and `stream$get_date` use `localtime` and
discard the offset and daylight saving flag. Cluck keeps that local default and records the
zone and offset so it can distinguish two instants that read the same on a clock.

Cluck implements the date operations in III.9. The [image stream operations](../../cluck_internals/image-streams.md)
in III.6 preserve the local fields, zone and fold through `date$encode` and `date$decode`.
`istream$get_date` and `istream$set_date` use the same file times as text streams.

| Area | 1979 Manual | PCLU | Cluck |
| --- | --- | --- | --- |
| Representation | Unspecified immutable date | Six bare `int` fields | Zoned instant with fields, UTC offset, zone name, and fold |
| Calendar validation | Per-field bounds shown, leap rules silent | Independent field bounds (accepts 31 April) | Proleptic Gregorian month lengths and leap-year rules for every positive `int` year |
| Time zones | Silent | None (`now` discards local offset) | Local zone by default, plus IANA zones, `"UTC"`, and fixed offsets |
| DST gaps | Silent | Accepted as ordinary numbers | Signal `bad_format` in `create`, `create_with_tz`, and `create_with_fold` |
| DST repeated hours | Silent | Indistinguishable from each other | Tracked by instant, offset, and fold (`0` earlier, `1` later) |
| Equality (`=`) | "The obvious equal" and §13.3 substitution | Six-field structural equality | Same instant, UTC offset, and normalized zone string |
| Ordering (`<`, `<=`, `>`, `>=`) | "Earlier than" | Lexicographic on six integers | Chronological by instant, with `<=` and `>=` requiring strict equality on ties |
| `stream$set_date` | Sets storage-file modification date | Always signals `not_possible("cannot set date")` | Flushes output, sets and verifies modification time, preserves access time |
| Formatting | Example `"12 January 1978 01:36:59"` | Unpadded day, two-digit clock fields | Matches PCLU, with no zone suffix |

## Standard Operations

Use `d.day` as shorthand for `date$get_day(d)`, `a = b` for `date$equal(a, b)`, and `a ~= b` for
its negation. Call `now()` directly. A top-level procedure named `now` shadows the built-in.

| Operation | Shorthand | Signature | Behavior in Cluck |
| --- | --- | --- | --- |
| `now` | — | `proctype () returns (date)` | Free procedure returning the current instant in the local zone. |
| `date$create` | — | `proctype (int, int, int, int, int, int) returns (date) signals (bad_format)` | Takes `day, month, year, hour, minute, second` in the local zone. Rejects invalid calendar dates and DST gaps with `bad_format`. Picks the earlier occurrence during a fall-back fold. |
| `date$get_all` | — | `proctype (date) returns (int, int, int, int, int, int)` | Returns `day, month, year, hour, minute, second` in the date's zone. Unchanged by Cluck's zone and fold extensions. |
| `date$get_day` | `d.day` | `proctype (date) returns (int)` | Day of month (`1..31`). |
| `date$get_month` | `d.month` | `proctype (date) returns (int)` | Month of year (`1..12`). |
| `date$get_year` | `d.year` | `proctype (date) returns (int)` | Positive year (`1..9223372036854775807`). |
| `date$get_hour` | `d.hour` | `proctype (date) returns (int)` | Hour (`0..23`). |
| `date$get_minute` | `d.minute` | `proctype (date) returns (int)` | Minute (`0..59`). |
| `date$get_second` | `d.second` | `proctype (date) returns (int)` | Second (`0..59`). |
| `date$unparse` | — | `proctype (date) returns (string)` | Formats date and time without zone or offset, such as `"5 January 1978 01:02:03"`. |
| `date$unparse_date` | — | `proctype (date) returns (string)` | Formats calendar date only, such as `"5 January 1978"`. |
| `date$unparse_time` | — | `proctype (date) returns (string)` | Formats clock time only, such as `"01:02:03"`. |
| `date$equal` | `a = b` | `proctype (date, date) returns (bool)` | True when both dates have the same instant, UTC offset, and normalized zone string. |
| `date$similar` | — | `proctype (date, date) returns (bool)` | Identical to `date$equal`. |
| `date$copy` | — | `proctype (date) returns (date)` | Returns its argument unchanged. |
| `date$lt` | `a < b` | `proctype (date, date) returns (bool)` | True when `a`'s instant is strictly earlier than `b`'s instant. |
| `date$le` | `a <= b` | `proctype (date, date) returns (bool)` | True when `a < b` or `a = b`. |
| `date$gt` | `a > b` | `proctype (date, date) returns (bool)` | True when `a`'s instant is strictly later than `b`'s instant. |
| `date$ge` | `a >= b` | `proctype (date, date) returns (bool)` | True when `a > b` or `a = b`. |

## Cluck Extensions

Like `now`, `now_utc` is a free procedure and can be shadowed by a user-defined procedure
of the same name.

| Operation | Shorthand | Signature | Behavior in Cluck |
| --- | --- | --- | --- |
| `now_utc` | — | `proctype () returns (date)` | Free procedure returning the current instant in `"UTC"`. |
| `date$create_with_tz` | — | `proctype (int, int, int, int, int, int, string) returns (date) signals (bad_format, unknown_tz)` | Creates a date from `day, month, year, hour, minute, second, tz`. Rejects invalid fields and DST gaps with `bad_format`, and unrecognized zones with `unknown_tz`. Picks fold `0` on a repeated hour. |
| `date$create_with_fold` | — | `proctype (int, int, int, int, int, int, string, int) returns (date) signals (bad_format, unknown_tz)` | Like `create_with_tz`, plus a trailing `fold` (`0` for unique or earlier occurrence, `1` for later occurrence). Rejects `fold` outside `0..1` and rejects `fold = 1` on a unique wall-clock time as `bad_format`. |
| `date$convert_to_tz` | — | `proctype (date, string) returns (date) signals (overflow, unknown_tz)` | Projects the same instant into another zone. Signals `unknown_tz` on an unrecognized zone, and `overflow` if the projected year falls below `1` or above `9223372036854775807`. |
| `date$to_utc` | — | `proctype (date) returns (date) signals (overflow)` | Projects the same instant into `"UTC"`. Signals `overflow` if the UTC year falls outside `1..9223372036854775807`. |
| `date$get_all_with_tz` | — | `proctype (date) returns (int, int, int, int, int, int, string)` | Returns `day, month, year, hour, minute, second, tz`. Unchanged by fold support. |
| `date$get_all_with_fold` | — | `proctype (date) returns (int, int, int, int, int, int, string, int)` | Returns `day, month, year, hour, minute, second, tz, fold`. All eight values round-trip through `create_with_fold` under the same time-zone rules. |
| `date$get_tz` | `d.tz` | `proctype (date) returns (string)` | Returns the date's normalized zone identifier string. |
| `date$get_utc_offset` | `d.utc_offset` | `proctype (date) returns (int)` | Returns the UTC offset at that instant in signed seconds east of UTC. |
| `date$get_fold` | `d.fold` | `proctype (date) returns (int)` | Returns `0` for an unambiguous date or the earlier occurrence of a repeated hour, and `1` for the later occurrence. |
| `date$is_ambiguous` | — | `proctype (date) returns (bool)` | Returns `true` when `d`'s wall-clock time occurs twice in `d.tz`, and `false` otherwise. |
| `date$earlier` | — | `proctype (date) returns (date)` | Selects the earlier occurrence (`fold = 0`) of `d`'s wall-clock time in `d.tz`. Identity for unambiguous dates. |
| `date$later` | — | `proctype (date) returns (date)` | Selects the later occurrence (`fold = 1`) of `d`'s wall-clock time in `d.tz`. Identity for unambiguous dates. |
| `date$same_instant` | — | `proctype (date, date) returns (bool)` | Returns `true` when both dates represent the same physical instant regardless of zone or offset. |

## Calendar Rules and Formatting

Cluck uses the proleptic Gregorian calendar across every positive 64-bit signed CLU `int` year,
from `1` through `9,223,372,036,854,775,807`. Months have their Gregorian lengths, and a year is a
leap year when divisible by `4` unless divisible by `100` and not by `400`. Hours run `0..23`, and
minutes and seconds run `0..59`. Leap second `60` is not accepted.

`date$unparse`, `date$unparse_date`, and `date$unparse_time` preserve the classic manual output
format without adding a time zone or offset. Days are unpadded, months use full English names,
years print all decimal digits with no leading zeros, and clock fields are zero-padded to two
digits.

```clu
start_up = proc ()
    out: stream := stream$primary_output()

    sample: date := date$create_with_tz(5, 1, 1978, 1, 2, 3, "UTC")
    stream$putl(out, date$unparse(sample))
    stream$putl(out, date$unparse_date(sample))
    stream$putl(out, date$unparse_time(sample))

    leap: date := date$create_with_tz(29, 2, 2000, 12, 0, 0, "UTC")
    stream$putl(out, "Leap day valid " || date$unparse_date(leap))

    date$create_with_tz(29, 2, 1900, 12, 0, 0, "UTC")
        except when bad_format:
            stream$putl(out, "29 February 1900 rejected as bad_format")
        end

    date$create_with_tz(31, 4, 2026, 0, 0, 0, "UTC")
        except when bad_format:
            stream$putl(out, "31 April 2026 rejected as bad_format")
        end
end start_up
```

## Time Zones and Local Time

### Explicit Zone Strings

`date$create_with_tz`, `date$create_with_fold`, and `date$convert_to_tz` accept three forms of
zone string and normalize them before storing them on the resulting `date`.

- **UTC.** `"UTC"` and `"Z"` both normalize to `"UTC"` with offset `0`.
- **Fixed numeric offsets.** Strings written as `+HH:MM`, `-HH:MM`, `+HH:MM:SS`, or `-HH:MM:SS`
  with `HH` in `00..23` and `MM` and `SS` in `00..59`. Any zero offset (`"+00:00"`, `"-00:00"`,
  `"+00:00:00"`, `"-00:00:00"`) normalizes to `"UTC"`. Non-zero offsets ending in `:00` drop the
  trailing seconds (`"+05:45:00"` normalizes to `"+05:45"`), while offsets with non-zero seconds
  keep all nine characters (`"+05:45:30"`).
- **Named IANA zones.** Identifiers containing a slash such as `"Europe/London"`,
  `"America/New_York"`, or `"America/Argentina/Buenos_Aires"`. Names may be up to 255 characters
  long and may contain only ASCII letters, digits, `_`, `+`, `-`, and `/`, with no leading,
  trailing, or doubled slashes and no `right/` or `posix/` prefix. Cluck loads them as regular
  files from `TZDIR` when that environment variable is set and non-empty, or from
  `/usr/share/zoneinfo` otherwise. Match the installed spelling exactly, even on case-insensitive
  filesystems. For example, `"europe/london"` signals `unknown_tz`.

Anything else signals `unknown_tz`. That includes empty strings, abbreviations such as `"BST"` or
`"EST"`, slashless aliases such as `"EST5EDT"` or `"UTC0"`, filesystem paths such as
`"/etc/localtime"`, relative traversals such as `"../UTC"`, `libc:` names, out-of-range offsets
such as `"+24:00"` or `"-01:60"`, and strings containing NUL bytes.

Because zone strings are normalized at construction time, two dates at the same instant created
with `"Z"` and `"-00:00"` (or `"+05:45"` and `"+05:45:00"`) are equal.

```clu
start_up = proc ()
    out: stream := stream$primary_output()

    a: date := date$create_with_tz(1, 1, 2026, 0, 30, 0, "+05:45")
    b: date := date$convert_to_tz(a, "+05:45:00")
    if a = b then
        stream$putl(out, "Normalized equal " || a.tz)
    end

    in_utc: date := date$convert_to_tz(a, "Z")
    in_sydney: date := date$convert_to_tz(a, "Australia/Sydney")
    stream$putl(out, "UTC    " || date$unparse(in_utc) || " (" || in_utc.tz || ")")
    stream$putl(out, "Sydney " || date$unparse(in_sydney) || " (" || in_sydney.tz || ")")

    date$convert_to_tz(a, "BST")
        except when unknown_tz:
            stream$putl(out, "Abbreviation BST rejected as unknown_tz")
        end
end start_up
```

### Local Time Zone Resolution

`now`, `date$create`, and `stream$get_date` use the process's local time zone.

1. Cluck checks the `TZ` environment variable first and strips an optional leading `:`.
2. Empty `TZ`, `"UTC0"`, `"GMT"`, and `"GMT0"` select `"UTC"`.
3. In addition to the three explicit zone forms above, `TZ` may name an installed slashless
   zoneinfo alias, an absolute zone file path, or a POSIX TZ rule such as
   `EST5EDT,M3.2.0/2,M11.1.0/2` or `JST-9`. Cluck never modifies `TZ`.
4. When `TZ` is unset, Cluck reads `/etc/localtime`, falling back to `"UTC"` if that file does not
   exist.

For `/etc/localtime` and absolute `TZ` paths, Cluck follows symlinks first. It records the
name after `/zoneinfo/` or `/zoneinfo.default/` only if that name is a valid installed
[explicit zone](#explicit-zone-strings). For example, a link through `posix/` that ultimately
resolves to `/usr/share/zoneinfo/Europe/London` gives `d.tz = "Europe/London"`.

If the resolved name still starts with `posix/` or `right/`, Cluck loads the file directly,
just as it does for a copied `/etc/localtime`. On success, `d.tz` holds the UTC offset at that
instant, such as `"+01:00"` or `"UTC"`. Slashless aliases and POSIX rules also use fixed offsets.
You can pass these labels back to `date$create_with_tz`, `date$create_with_fold`, and
`date$convert_to_tz`.

Cluck cannot load files containing leap-second records, common under `right/`, even if copied.
It also rejects `TZ` values that start with `posix/` or `right/`, such as `posix/Europe/London`.
In either case, `now()` and `date$create` report `failure("cannot resolve time zone")`, and
`stream$get_date` signals `not_possible`.

## Daylight Saving Transitions and Folds

Clocks in named IANA zones can jump forward or fall back when daylight saving rules change.

### Spring-Forward Gaps

When clocks jump forward, the skipped wall-clock times never exist in that zone. For example,
`"Europe/London"` springs forward on 29 March 2026 from `00:59:59` GMT to `02:00:00` BST, so
`29 March 2026 01:30:00` does not exist. `date$create`, `date$create_with_tz`, and
`date$create_with_fold` all signal `bad_format` for a skipped wall-clock time.

### Fall-Back Folds

When clocks fall back, a range of wall-clock times occurs twice. On 25 October 2026 in
`"Europe/London"`, clocks move back from `01:59:59` BST (`+01:00`) to `01:00:00` GMT (`+00:00`).
As a result, `25 October 2026 01:30:00` occurs twice.

| London time | `d.fold` | `d.utc_offset` in seconds | Time in UTC |
| --- | --- | --- | --- |
| 01:30 BST (earlier) | 0 | 3600 | 00:30 |
| 01:30 GMT (later) | 1 | 0 | 01:30 |

The interval between occurrences depends on the zone's rules. On Lord Howe Island
(`"Australia/Lord_Howe"`), the daylight saving change is 30 minutes.

`date$create` and `date$create_with_tz` always select the earlier occurrence (`fold = 0`). The
later occurrence (`fold = 1`) arises from `date$convert_to_tz`, `now`, `stream$get_date`,
`date$later`, or `date$create_with_fold`.

### Working with Folds

Use `date$is_ambiguous(d)` to check whether a time occurs twice. Select either occurrence with
`date$earlier(d)` or `date$later(d)`. Both return `d` unchanged for a unique time. When creating a
date from fields, `date$create_with_fold` accepts `0` for a unique or earlier time and `1` only
for a later occurrence. Any other choice signals `bad_format`.

Both occurrences of a repeated hour share the same six integers from `date$get_all` and the same
seven values from `date$get_all_with_tz`, so feeding `get_all_with_tz` back into `create_with_tz`
always rebuilds the earlier occurrence. Feeding all eight values from `date$get_all_with_fold` into
`date$create_with_fold` round-trips to an equal `date` as long as the same time-zone rules are
installed.

Only named IANA zones can have folds. UTC and fixed offsets always give `d.fold = 0` and
`date$is_ambiguous(d) = false`. When the local zone falls back to a fixed-offset label, the
offset itself distinguishes the two occurrences, for example `"-04:00"` and `"-05:00"`.

```clu
start_up = proc ()
    out: stream := stream$primary_output()

    % 25 October 2026 01:30:00 occurs twice in Europe/London (00:30 UTC then 01:30 UTC).
    first: date := date$create_with_tz(25, 10, 2026, 1, 30, 0, "Europe/London")
    second: date := date$later(first)

    stream$putl(out, "First  UTC " || date$unparse_time(date$to_utc(first)) ||
        " fold " || int$unparse(first.fold))
    stream$putl(out, "Second UTC " || date$unparse_time(date$to_utc(second)) ||
        " fold " || int$unparse(second.fold))

    if date$is_ambiguous(first) cand date$is_ambiguous(second) then
        stream$putl(out, "Both occurrences report ambiguous")
    end
    if date$earlier(second) = first cand first < second then
        stream$putl(out, "earlier(second) matches first and first < second")
    end

    d, mo, y, h, mi, s: int, tz: string, fold: int := date$get_all_with_fold(second)
    rebuilt: date := date$create_with_fold(d, mo, y, h, mi, s, tz, fold)
    if rebuilt = second then
        stream$putl(out, "Eight-field round-trip preserved second occurrence")
    end

    ordinary: date := date$create_with_tz(1, 7, 2026, 12, 0, 0, "Europe/London")
    if ~date$is_ambiguous(ordinary) cand date$later(ordinary) = ordinary then
        stream$putl(out, "Ordinary date is unambiguous and later is identity")
    end

    date$create_with_fold(1, 7, 2026, 12, 0, 0, "Europe/London", 1)
        except when bad_format:
            stream$putl(out, "fold = 1 on unique time rejected as bad_format")
        end

    date$create_with_fold(25, 10, 2026, 1, 30, 0, "+00:00", 1)
        except when bad_format:
            stream$putl(out, "fold = 1 on fixed offset rejected as bad_format")
        end
end start_up
```

## Equality and Ordering

Use `date$same_instant(a, b)` to check whether two dates refer to the same moment.
`date$equal` (`=`) and `date$similar` also require matching UTC offsets and normalized zone
names. For example, noon in London on 1 January 2026 has the same offset and formatted output
as noon UTC. The two values are unequal because `d.tz` distinguishes them. This preserves the
substitution rule in §13.3 of the manual.

Ordering operations compare physical instants, while tying `<=` and `>=` to strict equality.

- `a < b` is true when `a`'s instant is strictly earlier than `b`'s instant.
- `a > b` is true when `a`'s instant is strictly later than `b`'s instant.
- `a <= b` is true when `a < b` or `a = b`.
- `a >= b` is true when `a > b` or `a = b`.

This rule has an important consequence for cross-zone comparisons. When `a` and `b` represent the
same physical instant in two different zones, all five operators `<`, `<=`, `=`, `>=`, and `>`
evaluate to `false`, while `~=` and `date$same_instant(a, b)` evaluate to `true`.

Within a single zone, the operators form a total order, including across a fall-back fold.
To sort dates from different zones by instant, use `a < b` directly. To test whether `a` is
earlier than or simultaneous with `b`, use `a < b cor date$same_instant(a, b)`.

These comparisons work across the full year range. Converting with `date$to_utc` first can
signal `overflow` at either end of that range. For example, midnight on 1 January of year 1
in `"+01:00"` falls an hour before the start of year 1 in UTC.

```clu
start_up = proc ()
    out: stream := stream$primary_output()

    london: date := date$create_with_tz(1, 1, 2026, 12, 0, 0, "Europe/London")
    utc: date := date$to_utc(london)

    if date$same_instant(london, utc) then
        stream$putl(out, "Same physical instant")
    end
    if ~(london < utc) cand ~(london <= utc) cand ~(london = utc)
        cand ~(london >= utc) cand ~(london > utc) then
        stream$putl(out, "All five standard relational operators are false across zones")
    end

    early: date := date$create_with_tz(25, 10, 2026, 1, 30, 0, "Europe/London")
    late: date := date$create_with_fold(25, 10, 2026, 1, 30, 0, "Europe/London", 1)
    if early < late cand early <= late cand early ~= late then
        stream$putl(out, "Repeated hour orders earlier before later in the same zone")
    end
end start_up
```

## Signals and Failures

Date constructors and conversions declare signals for invalid inputs. File operations signal
`not_possible(string)` for file errors. Clock and resource failures can raise `failure(string)`.

| Condition | Operation | Signal or failure |
| --- | --- | --- |
| Out-of-range calendar or clock field, invalid month day, or non-leap 29 February | `create`, `create_with_tz`, `create_with_fold` | `bad_format` |
| Spring-forward DST gap | `create`, `create_with_tz`, `create_with_fold` | `bad_format` |
| `fold` outside `0..1`, or `fold = 1` on a unique time or fixed offset | `create_with_fold` | `bad_format` |
| Unrecognized or forbidden zone string | `create_with_tz`, `create_with_fold`, `convert_to_tz` | `unknown_tz` |
| Converted year below `1` or above `9,223,372,036,854,775,807` | `convert_to_tz`, `to_utc` | `overflow` |
| Unresolvable local time zone (`TZ` invalid) | `now`, `date$create` | `failure("cannot resolve time zone")` |
| System clock unreadable or outside representable range | `now`, `now_utc` | `failure("cannot read system clock")` or `failure("cannot represent system time")` |
| Closed stream, string stream, non-regular file, out-of-range timestamp, clamp mismatch, or unresolvable local zone on read | `stream$get_date`, `stream$set_date` | `not_possible(string)` |
| Memory exhaustion during allocation | All allocating operations | `failure("out of memory")` |

In `date$create_with_tz` and `date$create_with_fold`, calendar and clock bounds (along with `fold`
being `0` or `1`) are checked before zone lookup, so an invalid calendar date or out-of-range fold
with an unknown zone signals `bad_format`. Checking for a DST gap or rejecting `fold = 1` on a
unique wall-clock time requires loading the zone first, so an unrecognized zone on otherwise valid
fields signals `unknown_tz`.

```clu
start_up = proc ()
    out: stream := stream$primary_output()

    date$create_with_tz(29, 3, 2026, 1, 30, 0, "Europe/London")
        except when bad_format:
            stream$putl(out, "Caught DST gap as bad_format")
        end

    date$create_with_tz(1, 1, 2026, 0, 0, 0, "Nowhere/Here")
        except when unknown_tz:
            stream$putl(out, "Caught unknown zone as unknown_tz")
        end

    early: date := date$create_with_tz(1, 1, 1, 0, 0, 0, "+01:00")
    date$to_utc(early)
        except when overflow:
            stream$putl(out, "Caught year-0 conversion as overflow")
        end
end start_up
```

## Dates and File Times

| Operation | Shorthand | Signature |
| --- | --- | --- |
| `stream$get_date` | `f.date` | `proctype (stream) returns (date) signals (not_possible(string))` |
| `stream$set_date` | `f.date := d` | `proctype (stream, date) signals (not_possible(string))` |

- **`stream$get_date`** reads the storage file's modification time (`st_mtime`) to whole seconds
  and projects that instant into the local time zone. Because the file timestamp is a UTC instant,
  reading a file modified during a repeated time in a named zone preserves the occurrence (`fold = 0`
  or `fold = 1`).
- **`stream$set_date`** writes `d`'s physical instant (in whole seconds, regardless of `d.tz`) to
  the storage file's modification time while preserving its access time. On a writable stream,
  Cluck flushes buffered output before setting the timestamp so closing the stream does not
  overwrite it.
- **Clamp verification.** After updating the modification time, Cluck reads the file metadata back
  and checks that the filesystem stored the exact requested second. If the filesystem silently
  clamped the timestamp, Cluck attempts to restore the previous modification time and signals
  `not_possible`. Because the update and verification are separate system calls, concurrent writes
  to the same file can interfere.
- **Open-mode updates.** As specified in Appendix III.4, opening a storage file in `"write"` or
  `"append"` mode updates its modification time even if nothing is written. When appending to a
  file owned by another user, if the operating system rejects updating only the modification time,
  Cluck falls back to updating both access and modification times to the current time.
- **Unsupported streams and limits.** Closed streams, string streams, non-regular files (such as
  terminals, pipes, or `/dev/null`), timestamps outside the host `time_t` or CLU year range, and
  unresolvable local time zones during `stream$get_date` all signal `not_possible(string)`.

This example creates a file in the current directory and prints its name so you can remove it
afterward. It uses `date$same_instant` because the timestamp is written in UTC and read back
in local time.

```clu
start_up = proc ()
    out: stream := stream$primary_output()
    path: file_name := file_name$make_temp(".", "dates", "demo")

    stamp: date := date$create_with_tz(25, 10, 2026, 1, 30, 0, "UTC")

    writer: stream := stream$open(path, "write")
    stream$putl(out, "Created " || file_name$unparse(path))
    stream$putl(writer, "timestamped content")
    writer.date := stamp
    stream$close(writer)

    reader: stream := stream$open(path, "read")
    loaded: date := reader.date
    stream$close(reader)

    if date$same_instant(loaded, stamp) then
        stream$putl(out, "File mtime matches " || date$unparse(date$to_utc(loaded)) || " UTC")
    end

    stream$get_date(reader)
        except when not_possible (why: string):
            stream$putl(out, "Closed stream signaled not_possible (" || why || ")")
        end
end start_up
```

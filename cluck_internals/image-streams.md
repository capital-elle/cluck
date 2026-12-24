# Image streams

An `istream` reads and writes binary image files that store a sequence of encoded CLU values.
A program writes values with each type's `encode` operation and reconstructs them by calling the
matching `decode` operations in the same order.

[Appendix III.6](../clu_docs/clu_reference_manual.pdf) specifies the `istream` operations and
requires a matching `decode` to return a similar value. The file format and limits below are
Cluck's choices.

## Opening and resetting a file

An image file is a regular file. Its header contains the seven ASCII bytes `CLUCKIM` followed
by the version byte `0x01`. An empty image file contains just this eight-byte header.

In `"read"` mode, `istream$open` checks all eight header bytes and signals
`not_possible("wrong file type")` if the header is missing or does not match.

In `"write"` and `"append"` modes, `istream$open` takes a nonblocking advisory lock before
modifying the file. In `"write"` mode, it replaces the file contents with a fresh header.

In `"append"` mode, `istream$open` creates a missing file and requires read access to inspect
an existing file. Once the writer holds the lock, it writes the header if the file has zero bytes.
This lets a writer recover if a previous writer created the file but never wrote the header.
For a nonempty file, `istream$open` checks only the header. An invalid header signals
`not_possible("wrong file type")`. Only the CLU program knows which decoders to call.

On a read stream, `istream$reset` seeks to byte 8. On a write stream, `istream$reset` seeks to
byte 8 and clears the payload, because overwriting a long object with a shorter one would leave a
misleading suffix. An append stream keeps the operating system's append guarantee, so
`istream$reset` signals `not_possible`.

Call `istream$close` to release the file and report lost buffered output, as with a text
`stream`. `istream$get_name` still returns the opening file name
after the stream is closed. `istream$empty` checks for a remaining byte without consuming it and
returns `true` when no input is possible. A hard read error signals `failure`.

## Version 1

Each built-in value starts with a one-byte kind. Every word is eight bytes in little-endian order.
Integers are signed two's complement. Counts, byte lengths, and tag indexes are unsigned. A byte
string is a length word followed by that many bytes, including any NUL bytes.

| Kind (hex) | Type | Bytes after the kind |
| --- | --- | --- |
| 01 | null | none |
| 02 | bool | one byte, 0 or 1 |
| 03 | int | one integer |
| 04 | real | one IEEE 754 binary64 word, normal or signed zero |
| 05 | char | one byte |
| 06 | string | byte string |
| 07 | file_name | unparsed path as a byte string |
| 08 | date | day, month, year, hour, minute and second as integers, zone as a byte string, then one fold byte |
| 09 | array | integer low bound, count, then elements in index order |
| 0a | sequence | count, then elements in index order |
| 0b, 0c | record, struct | field count, then fields in lexicographic name order |
| 0d, 0e | oneof, variant | zero-based index in lexicographic tag order, then the active payload |

Inside a compound value, each element, field, or active payload starts with the hex marker byte
`ff` before its component encoding. Even a cluster whose `encode` writes no bytes costs one byte
per child. `file_name$decode` parses paths through `file_name$parse`. `date$decode` reconstructs
dates through `date$create_with_fold` using the reader's time-zone rules. Zone identifiers have
the same 255-byte limit as in the date library. A missing zone or an invalid local time or fold
prevents that host from decoding the date.

Encoding or decoding a compound type requires the corresponding `encode` or `decode` operation on
every component type, including inactive alternatives. The compiler supplies procedure records
with the signatures `proctype (T, istream) signals (not_possible(string))` and
`proctype (istream) returns (T) signals (end_of_file, not_possible(string))`. Encoding writes a
shared object once per occurrence, and decoding builds an independent object for each occurrence.
The format has no back-references, so cyclic structures hit the nesting or size limit. Before
invoking user callbacks on a mutable container, the runtime takes a shallow snapshot.

As in [the type parameter design](type-parameters.md#image-streams), the rule in Appendix II.14
that `any` has no operations takes precedence over the general wording in Appendix III.6. For
example, `array[any]$encode` fails at compile time. Procedure types, iterator types, `stream`, and
`istream` provide `encode` and `decode`, but every call signals `not_possible` without
transferring bytes. A process address has no meaning in another program.

## Limits and errors

Before allocating memory, the decoder checks each byte length and child count against the file
size minus the current buffered position. It validates array bounds, field counts, and tag indexes
before use. Each outer built-in call on an `istream` gets a 64 MiB budget shared by its nested
calls. The runtime charges 8 bytes plus payload length per byte string, and 64 bytes plus 8 bytes
per child for each compound value. These charges bound allocation requests even for sparse files.
They approximate storage costs and exclude work done by user code.

The runtime allows up to 1,024 nested compounds. A linked list with a `oneof` and a `record` at each
link uses two levels per link.

End of file before a value signals `end_of_file`. A truncated payload, missing child, invalid
value, or detected kind mismatch signals `not_possible("bad format")`. The format omits field
names and type schemas, so two different records with the same field encodings may be
indistinguishable. Codecs transfer bytes as they run. A failed operation may leave a partial value
in the file or leave the stream cursor partway through one. Reset a write stream before reuse, or
discard the incomplete output.

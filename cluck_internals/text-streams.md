# Text streams

[Appendix III.4](../clu_docs/clu_reference_manual.pdf) says `"append"` mode for `stream$open` should
guarantee exclusive access to storage files if possible, while Appendix III.3 disclaims guarantees
about what happens to a file after a stream is opened.

`stream$open` uses line buffering for both `"write"` and `"append"`. At each newline, a new reader
can see the completed line even while the writer is still open. A partial line can stay in the
buffer until a newline, flush, close, or a full buffer. Standard streams keep their own buffering.

Cluck text streams take no lock in any mode. Several streams or programs may append to one file.
In `"append"` mode, `O_APPEND` and line buffering help keep short lines from different writers
together.

Cluck does not use `flock` on text streams:

- `flock` is advisory, so shell `>>` and other non-CLU programs ignore it.
- Locking would reject programs that share a log correctly.
- An unclosed stream would keep the lock until exit, so reopening the same file would fail.

In its source, PCLU never locks either stream type and writes file output at each newline.

[Image streams](image-streams.md) keep their nonblocking advisory lock for `"write"` and `"append"`
modes to protect header initialization and binary values from interleaving.

## Limits

- A line can still be split if the stdio buffer fills partway through it. The buffer is 4 KiB on the
  ext4 and tmpfs systems tested, so this takes a line, or a single multi-line `stream$puts`, of
  about that size.
- A `"write"` stream open at the same time can truncate or overwrite appended data, as in C stdio.

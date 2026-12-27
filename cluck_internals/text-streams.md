# Text streams

[Appendix III.4](../clu_docs/clu_reference_manual.pdf) says `"append"` mode for `stream$open` should
guarantee exclusive access to storage files if possible, while Appendix III.3 disclaims guarantees
about what happens to a file after a stream is opened.

Cluck text streams take no lock in any mode. Several streams or programs may append to one file.
`"append"` mode opens the file with `O_APPEND` and uses line buffering: each completed line is
written when its newline is output, so short lines from programs sharing a log stay whole. A partial
line waits for a newline, flush, close, or a full buffer.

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
- `"write"` text streams remain fully buffered: `stream$putl` output is not visible to a stream
  opened for reading until flush, close, or a full buffer.

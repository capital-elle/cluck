# CLU Reference Materials

This directory holds reference materials for the CLU programming language used
while developing `cluck`.

## CLU Library

- [Dates and Time Zones](library/dates.md) covers `date`, clocks, file timestamps, and Cluck's
  extensions, with runnable examples and a comparison with the manual and PCLU.

## Where the manual disagrees with itself

### Remainder on reals

Section 7.4 on page 24 of the *CLU Reference Manual* lists `mod (//)` among the operations of
`real`. Section 10.7 on pages 49 and 50 says `x // y` is shorthand for `T$mod(x, y)`, where `T` is
the type of the first operand. Appendix II.4 on pages 102 to 104 defines each `real` operation and
has no `mod`.

Cluck follows Appendix II.4, as PCLU does. Both `//` on reals and `real$mod` are compile-time
errors. The manual gives no signature or signals for `real$mod` and no rule for signs or rounding.
For example, `-7.0 // 3.0` would be `2.0` under the rule for `int$mod`, but `-1.0` under C's `fmod`.
The `//` operator on integers is unaffected and calls `int$mod`, which Appendix II.3 defines.

```clu
start_up = proc()
    i: int := 7 // 2          % int$mod(7, 2), which is 1
    r: real := 7.0 // 2.0     % rejected: real has no mod operation
end start_up
```

Cluck rejects the second statement with `type Real has no operation 'mod'`.

## `clu_reference_manual.pdf`

- **Title:** *CLU Reference Manual*
- **Authors:** Barbara Liskov, Russ Atkinson, Toby Bloom, Eliot Moss, Craig
  Schaffert, Bob Scheifler, and Alan Snyder
- **Institution:** Massachusetts Institute of Technology, Laboratory for Computer
  Science (Cambridge, MA)
- **Report Number:** MIT/LCS/TR-225
- **Date:** October 1979
- **Sponsorship:** Supported in part by the Advanced Research Projects Agency of
  the Department of Defense (monitored by the Office of Naval Research, contract
  N00014-75-C-0661) and the National Science Foundation (grant MCS74-21892 A01)
- **Original Source:**
  - [DSpace@MIT (`hdl.handle.net/1721.1/149509`)](https://hdl.handle.net/1721.1/149509)
  - [MIT CSAIL Publications Archive (`MIT-LCS-TR-225.pdf`)](https://publications.csail.mit.edu/lcs/pubs/pdf/MIT-LCS-TR-225.pdf)

### Distribution and Licensing

`clu_reference_manual.pdf` is a third-party historical technical report and is
**not** covered by `cluck`'s MIT License ([`../LICENSE`](../LICENSE)). The
Report Documentation Page (DD Form 1473, Block 16, p. 169) states:

> This document has been approved for public release and sale; its distribution
> is unlimited

It is bundled here unmodified solely as a language reference, with credit to the
original authors and the MIT Laboratory for Computer Science.

## `clu_grammar.bnf`

The [CLU grammar](clu_grammar.bnf) transcribes Appendix I (Syntax) of the
*CLU Reference Manual* for use with `cluck`.

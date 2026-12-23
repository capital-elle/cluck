# CLU Reference Materials

This directory holds reference materials for the CLU programming language used
while developing `cluck`.

## CLU Library

- [Dates and Time Zones](library/dates.md) covers `date`, clocks, file timestamps, and Cluck's
  extensions, with runnable examples and a comparison with the manual and PCLU.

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

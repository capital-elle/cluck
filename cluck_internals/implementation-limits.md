# Implementation limits

These limits are specific to cluck. The CLU language definition does not prescribe them.

## Constant values in equates

Cluck evaluates equates at compile time. Each time a procedure uses a constant sequence, struct, or
`oneof`, the compiler generates code to rebuild the value. A short expression such as
`sequence[int]$fill(1000000, 0)` could therefore generate a million calls at each use.

Cluck checks two limits on each value it builds during constant evaluation, including
intermediate results.

| Limit          | Maximum | How to count                                                                                                                                              |
| -------------- | ------: | --------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Expansion size |  65,536 | Add one for each sequence element, each struct field, and each `oneof` constructor, including nested values. Count repeated values each time they appear. |
| Nesting depth  |      64 | Follow the deepest path through the value, counting each sequence, struct, and `oneof` along the way.                                                     |

Only the active tag of a `oneof` contributes to these counts. An empty sequence counts as
one level of nesting and contributes zero elements. Giving part of a value its own name
doesn't reset either count.

### How many elements fit?

For a sequence filled with copies of the same value, divide 65,536 by the cost of one
element and round down.

| Element                                                  | Cost per element | Maximum sequence length |
| -------------------------------------------------------- | ---------------: | ----------------------: |
| Integer                                                  |                1 |                  65,536 |
| Struct with one integer field                            |                2 |                  32,768 |
| `oneof` containing an integer                            |                2 |                  32,768 |
| `oneof` containing another `oneof` containing an integer |                3 |                  21,845 |

For example, this equate exceeds the expansion limit. Each of the 32,769 elements adds
one sequence element and one constructor, for a total of 65,538.

```clu
item = oneof[n: int]
zeros = sequence[item]$fill(32769, item$make_n(0))
```

### Building larger values at run time

When a procedure needs a larger value, initialize a local variable with `:=`. The following
program calls `fill` at run time and reads the last element.

```clu
start_up = proc() returns (int)
    item = oneof[n: int]
    zeros: sequence[item] := sequence[item]$fill(32769, item$make_n(0))
    return (item$value_n(zeros[32769]))
end start_up
```

The two compile-time limits do not apply to this run-time construction. The program still
needs enough memory to hold the sequence.

## Errors reported per file

Cluck stops parsing a file after 20 syntax errors and prints a notice that there may be more.
The limit applies to each file independently. There is no limit across files.

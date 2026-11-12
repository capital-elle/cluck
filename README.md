# cluck - CLU Compiler (kinda)

## Introduction

Welcome to cluck -- the **CLU Compiler (kinda)**, a compiler for
the [CLU programing](https://en.wikipedia.org/wiki/CLU_(programming_language)) language, a programming language
developed by Turning Award winner Barbara Liskov in the 1970's at MIT. The language did not see much usage outside 
of MIT, but still introduced a number of key concepts that influenced later languages - including data abstractions,
iterators, generic types, and others.

Although there are limited practical reasons to use the language today, it's role in the history of software makes it
an interesting option to play with to see how language concepts evolved over time. However, there are limited compiler
options that exist - most notably [PCLU](https://github.com/nbuwe/pclu) (which was what we used when I learned CLU at
school)and [clu2c](http://woodsheep.jp/clu2c.html) both of which compile to C first. However they are not maintained,
and can be difficult to get working on your own system. This project is an attempt to make CLU work in a modern compiler
environment by building a LLVM front end for the language.

The name is a backronym -- "CLU Compiler (kinda)" -- and the "(kinda)" is intentional: this is meant to be a toy,
for playing around with the language rather than building production worthy software. Although it will have it's own
command line interface, it intends to be as compatible as possible with that of PCLU to be able to be used with
existing CLU projects that may still exist. But at
the end of the day, this project exists to try and let people interested in software engineering history play around
with a lesser known language that still has influence on the languages of today.

## Compiling and linking

Build an executable in one command:

```sh
cluck build demo.clu helpers.clu --runtime-dir ../cluck-std-lib/build -o demo
```

`build` compiles all sources together, then links only their emitted objects.
It keeps the `.clu.o` files alongside the sources for inspection and reuse.
Specification (`.spc`) files participate in compilation but are not linked.
Compilation errors prevent linking, including when old object files exist.

To compile and link separately:

```sh
cluck compile demo.clu helpers.clu
cluck link demo.clu.o helpers.clu.o --runtime-dir ../cluck-std-lib/build -o demo
./demo
```

`cluck <files>` remains shorthand for `cluck compile <files>`. Both accept the
same compiler options, including `--emit-assembly` and `--no-write`. Compilation
alone does not require the runtime library or a C++ driver.

Linking requires a working host C++ toolchain (`c++` by default). Select another
with `--driver g++` or `--driver clang++`. Repeat `--driver-arg=VALUE` to pass
additional arguments after the objects and runtime libraries (for example,
`--driver-arg=-lz` to link zlib), and use `--verbose` to display the command.
Use repeatable `--library PATH` for additional library archives that reference
CLU runtime symbols; these go after objects and before the runtime.
Driver flags such as `--driver-arg=-fuse-ld=lld` also work in this position.

Subcommands must precede their options: use `cluck build --emit-assembly x.clu`,
not `cluck --emit-assembly build x.clu`. For files literally named `build`,
`link`, `compile`, or `help`, use a path such as `./build` to avoid ambiguity.

`--runtime-dir` (or a nonempty `CLUCK_RUNTIME_DIR`) must point to a directory containing
`libcluck.a`. If `libgc.a` exists in the same directory, it is linked statically.
Otherwise, `-lgc` asks the host linker to find the installed garbage collector.
Use `--gc-library PATH` to select an explicit collector library instead.
The runtime is linked statically; the executable still uses system C/C++ libraries.

The initial link driver supports native Unix builds. Runtime archives must be
built for the same platform and a compatible C++ toolchain as the executable.

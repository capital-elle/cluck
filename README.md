# cluck - CLU Compiler (kinda)

## Introduction

Welcome to cluck -- the **CLU Compiler (kinda)**, a compiler for the
[CLU programing](<https://en.wikipedia.org/wiki/CLU_(programming_language)>) language, a programming
language developed by Turing Award winner Barbara Liskov in the 1970's at MIT. The language did not
see much usage outside of MIT, but still introduced a number of key concepts that influenced later
languages - including data abstractions, iterators, generic types, and others.

Although there are limited practical reasons to use the language today, it's role in the history of
software makes it an interesting option to play with to see how language concepts evolved over time.
However, there are limited compiler options that exist - most notably
[PCLU](https://github.com/nbuwe/pclu) (which was what we used when I learned CLU at school) and
[clu2c](http://woodsheep.jp/clu2c.html) both of which compile to C first. However they are not
maintained, and can be difficult to get working on your own system. This project is an attempt to
make CLU work in a modern compiler environment by building a LLVM front end for the language.

The name is a backronym -- "CLU Compiler (kinda)" -- and the "(kinda)" is intentional: this is meant
to be a toy, for playing around with the language rather than building production worthy software.
At the end of the day, this project exists to try and let people interested in software engineering
history play around with a lesser known language that still has influence on the languages of today.

## Status

cluck is currently in development, and does not yet implement the full CLU language.
See [Implementation limits](cluck_internals/implementation-limits.md) for details on constant equates
and [Dates and time zones](clu_docs/library/dates.md) for date and time-zone behavior.

## Installing from a release

Prebuilt Linux packages (`amd64`/`x86_64` and `arm64`/`aarch64`, built on Ubuntu 26.04) and macOS
Apple Silicon archives (`aarch64-apple-darwin`, targeting macOS 15+) are published on the GitHub
Releases page.

- **Debian/Ubuntu (`.deb`)**: Install with `sudo apt install ./cluck_<version>_<arch>.deb`. The
  package declares its dependencies on `libllvm22`, system runtime libraries, and a C++ compiler
  (`g++` or `clang`) for linking.
- **Linux tarball (`.tar.gz`)**: Unpack the archive and run `bin/cluck` (or add `bin/` to your
  `PATH`). The archive bundles `lib/libcluck.a` and `include/clu/abi.h`; you still need:
  - `libllvm22` (LLVM 22.1 shared library) and Ubuntu 26.04-compatible system libraries (`libc6`,
    `libgcc-s1`).
  - A host C++ compiler (`g++` or `clang++`) for `cluck build` and `cluck link`.
  - System IANA tzdata at run time for named time zones (under `/usr/share/zoneinfo`, or in the
    directory named by `TZDIR`).
- **macOS (Apple Silicon, Homebrew)**: Each release attaches a `cluck.rb` Homebrew formula that
  installs `cluck-<version>-aarch64-apple-darwin.tar.gz` and declares its dependency on `llvm@22`
  (Homebrew only publishes `llvm@22` bottles for Apple Silicon macOS 15+). Starting with the first
  published release, after `cluck.rb` is copied to `Formula/cluck.rb` in
  [`capital-elle/homebrew-cluck`](https://github.com/capital-elle/homebrew-cluck), install with:

  ```sh
  brew install capital-elle/cluck/cluck
  ```

  Or unpack the macOS tarball directly after installing `llvm@22` (`brew install llvm@22`) and
  Xcode Command Line Tools (`xcode-select --install`). The macOS binary is ad-hoc signed, not
  notarized; if downloaded in a browser, verify the checksum below and then clear the quarantine
  attribute (`xattr -d com.apple.quarantine bin/cluck`) before running it.

To verify downloaded files:

```sh
sha256sum -c --ignore-missing SHA256SUMS          # Linux
shasum -a 256 -c --ignore-missing SHA256SUMS      # macOS
gh attestation verify <file> --owner capital-elle
```

## Building cluck

This repository holds two pieces, which are built separately:

- `cluck`, the compiler, written in Rust, at the top level.
- libcluck, the runtime, written in C++20, in `runtime/`. Every compiled CLU program links against
  it, and it bundles the garbage collector and CCTZ time-zone library.

You need the following tools and data.

- Rust 1.88 or later.
- LLVM 22.1. The build finds `llvm-config` on your `PATH`, or under `LLVM_SYS_221_PREFIX` if you set
  it (for example `/usr/lib/llvm-22`).
- CMake 3.20 or later and a C++20 compiler (gcc or clang).
- Git, which CMake uses to fetch the garbage collector.
- Network access the first time you configure the runtime. CMake downloads googletest, the bdwgc
  garbage collector, and CCTZ into the build directory.
- System IANA tzdata at run time for named time zones (under `/usr/share/zoneinfo` on Linux and
  macOS, or in the directory named by `TZDIR`).

Build and test the runtime first. CMake builds must use a separate build directory:

```sh
cmake -S runtime -B runtime/build
cmake --build runtime/build
ctest --test-dir runtime/build
```

Then build and test the compiler:

```sh
cargo build --release
cargo test
```

The compiler ends up at `target/release/cluck`. The examples below call it `cluck`, so add
`target/release` to your `PATH` or use the full path. `cargo test` includes end-to-end tests that
compile CLU programs and link them against `runtime/build/libcluck.a`. Set `CLUCK_RUNTIME_DIR` to
use a runtime built somewhere else. Cargo doesn't rebuild the runtime, so run
`cmake --build runtime/build` again after you change it.

## Compiling and linking

Build an executable in one command:

```sh
cluck build demo.clu helpers.clu --runtime-dir runtime/build -o demo
```

`build` compiles all sources together, then links only their emitted objects. It keeps the `.clu.o`
files alongside the sources for inspection and reuse. Specification (`.spc`) files participate in
compilation but are not linked. Compilation errors prevent linking, including when old object files
exist.

To compile and link separately:

```sh
cluck compile demo.clu helpers.clu
cluck link demo.clu.o helpers.clu.o --runtime-dir runtime/build -o demo
./demo
```

`cluck <files>` remains shorthand for `cluck compile <files>`. Both accept the same compiler
options, including `--emit-assembly` and `--no-write`. Compilation alone does not require the
runtime library or a C++ driver.

Use `-O0`, `-O1`, `-O2`, or `-O3` with `cluck build`, `cluck compile`, or the shorthand to set
the LLVM optimization level. The default is `-O2`. You can also write `--opt-level 0` for `-O0`.
Each flag needs a valid level and the last one wins.

Try `cluck compile -O0 --emit-assembly demo.clu` to follow the source in `demo.clu.s`. At `-O0`
you can see calls to simple built-in iterators and their loop bodies that LLVM normally inlines
at `-O2`. The same level applies to the object file. It leaves the prebuilt runtime unchanged
and does not add debug information.

Linking requires a working host C++ toolchain (`c++` by default). Select another with `--driver g++`
or `--driver clang++`. Repeat `--driver-arg=VALUE` to pass additional arguments after the objects
and runtime libraries (for example, `--driver-arg=-lz` to link zlib), and use `--verbose` to display
the command. Use repeatable `--library PATH` for additional library archives that reference CLU
runtime symbols; these go after objects and before the runtime. Driver flags such as
`--driver-arg=-fuse-ld=lld` also work in this position.

Subcommands must precede their options: use `cluck build --emit-assembly x.clu`, not
`cluck --emit-assembly build x.clu`. For files literally named `build`, `link`, `compile`, or
`help`, use a path such as `./build` to avoid ambiguity.

`--runtime-dir` (or a nonempty `CLUCK_RUNTIME_DIR`) selects a directory containing `libcluck.a`.
Without either setting, `cluck` looks for `../lib/libcluck.a` next to its own executable (as in a
release archive or prefix install), and otherwise passes `-lcluck` so the host linker searches its
installed library paths. The runtime bundles both the garbage collector and CCTZ, so no separate
collector or time-zone archive is needed. An explicitly selected runtime is linked statically, while the executable still uses
system C/C++ libraries. On macOS, `cluck link` and `cluck build` pass `-framework CoreFoundation`
automatically for the embedded CCTZ library. Manual linking against `libcluck.a` on macOS must pass
`-framework CoreFoundation` as well.

The initial link driver supports native Unix builds. Runtime archives must be built for the same
platform and a compatible C++ toolchain as the executable.

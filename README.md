# Cluck standard library
Rather than implementing the entire library for the language in LLVM, this library provides core functionality
for the language.   

This is the raw C++ implementation of the library itself.  The CLU spc files are defined in cluck's module directly.

## Building

CMake builds must use a separate build directory so generated files and test
artifacts stay out of the source tree:

```sh
cmake -S . -B build
cmake --build build
ctest --test-dir build
```

The default static build embeds the Boehm GC object files in `libcluck.a`.
Consumers do not need to install or link a separate `libgc`. For example,
on Linux a C++ consumer can link with:

```sh
c++ main.o build/libcluck.a -pthread -ldl -o main
```

Normal platform libraries and the C++ runtime are still required. CMake
consumers linking the `cluck` target inherit its platform link requirements.

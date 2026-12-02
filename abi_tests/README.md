# ABI header checks

These checks compile the public ABI header as C11 and C++17. They do not link
or run a native module. `native_abi_header.c` is the example from
`cluck_internals/native-abi.md`, so a change to one must be copied to the other.
The runtime's `native_abi_tests` also links it and calls it against libcluck.

From the repository root, run:

```sh
make -C abi_tests
```

If the current directory is already `abi_tests`, run:

```sh
make
```

Set `CC` or `CXX` to select another GCC-compatible or Clang-compatible
compiler.

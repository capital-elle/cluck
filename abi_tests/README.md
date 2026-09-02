# ABI header checks

These checks compile the public ABI header as C11 and C++17. They do not link
or run a native module.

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

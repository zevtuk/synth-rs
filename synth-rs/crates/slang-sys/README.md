# Optional slang adapter

R9 uses slang v9.1 at `e0b33f942c8692e186330a6749b2a388ba4ec52f`.
The [build script](build-slang.sh) verifies the checkout before configuring
a static release build. The tested configuration uses Linux, C++20 with
libstdc++, GNU ar, CMake, Ninja, Python 3 and Git. The first build fetches
slang and its build dependencies. Cargo's default build requires none of
these native dependencies.

Run from the Cargo workspace.

```sh
crates/slang-sys/build-slang.sh
export SLANG_PREFIX="$PWD/build/install"
cargo test --locked -p slang-sys --features slang
cargo test --locked -p rtl-lower --features slang --test migration
cargo build --locked -p rtl-lower --features slang --example parity
python3 -B benchmarks/r0/parity.py --slang
```

Set `JOBS` for the native build and `CXX` for the adapter as needed. Use
the same compiler and ABI for both. Cargo checks the installed package
version. The build expects static svlang, fmt and mimalloc, single-header
Boost unordered containers and threading enabled. A different system
installation with the same version can have incompatible compile flags.
Use the script's prefix for repeatability.

## Ownership and errors

The C ABI in [adapter.cpp](adapter.cpp) has three operations. Compile a
source buffer and top into an immutable snapshot, look up a record by
checked index, and free the snapshot. Only the adapter accesses slang
classes. It selects elaborated instances, reads resolved port expressions
and types, evaluates constants and expands supported loop iterations.
C++ exceptions stop at the ABI. A diagnostic replaces partial records.
The compilation and source manager are destroyed before the first lookup.

The private Rust owner in [src/lib.rs](src/lib.rs) releases the snapshot
on success or error. It copies strings, bounds and child records while
the view is valid. The [safe importer](../slang-frontend/src/lib.rs)
resolves references to design-local IDs and inserts explicit conversions.
It calls no hardware passes. Call `slang_frontend::typed_rtl(path, text,
top)?.finish()?` and pass the result to [rtl-lower](../rtl-lower/README.md).
No serialization or borrowed source buffers are required.

The importer supports a single source buffer with multiple modules,
selected top, parameter specialization and generate scopes. It handles
the [comparison corpus](../../../docs/synth-rs/TypedRTL.md), including
typed arithmetic, conditional expressions, directional bindings, static
targets, process events, ordered writes, synchronous memory and
initializers. Its limits include 32 hierarchy levels, 16,384 expansions,
128 nested adapter frames and one million records. Loop support is scoped
to a single declared index with an evaluable initializer, condition and
step. Source includes, macro expansions, four-state literals, unsupported
port forms, explicit delays, user-defined types and general subroutines
are outside the tested profile. Use the native producer for multi-file
input. Slang compilation errors use `E_SLANG`. Unsupported forms and
validation failures keep their own diagnostic classes.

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

The C ABI in [adapter.cpp](adapter.cpp) compiles an ordered project and
top into an immutable snapshot. It exposes checked record and source file
lookups and a single release operation. Only the adapter accesses slang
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

R13 adds `slang_frontend::project(&[("child.sv", child), ("top.sv", top)], "top", &options)`.
The [project options](../../README.md#selecting-a-frontend) apply only during
compilation. Strings and pointer arrays remain owned by the caller. The
adapter copies source bytes and names before destroying the source manager.
Rust retains line offsets and checked spans after import. File indices
identify the buffer for each record. Macro locations use the invocation
and cross-buffer ranges collapse to the starting location.

[R14](../../benchmarks/r14/README.md) uses slang to resolve imports,
integral typedefs, type and value parameters, constant functions and array
queries. `Options.parameters` supplies named top-level integer overrides.
The adapter checks each coerced value before export.

[R15](../../benchmarks/r15/README.md) copies packed member offsets and
ordered assignment pattern elements. Rust checks slice bounds, applies
signed conversions and lowers fields to shared storage.

[R16](../../benchmarks/r16/README.md) exports the count and bounds of
fixed unpacked dimensions. Rust normalizes array data and ports, proves
index bounds and expands procedural indexed writes into static cases.

[R17](../../benchmarks/r17/README.md) exports fixed packed stream widths,
slice sizes and stream conversions. Rust builds the permutation and
expands bounded arithmetic into existing Typed RTL expressions.

[R19](../../benchmarks/r19/README.md) exports each automatic call with
fresh formal, local and result identities. Rust checks the destinations
and schedules copy-in and copy-back around the expanded body. The adapter
limits active calls to 32 and charges the shared expansion budget.

[R27](../../benchmarks/r27/README.md) adds explicit modport expressions,
internal inout connections and binary wired AND/OR resolution to the slang
frontend. The linked tests distinguish source and reference simulation.

[R29](../../benchmarks/r29/README.md) adds `-frontend slang -settled` for
single-driver combinational logic with masked X/Z literal bits, bounded
delays and explicit drive strengths. Observe binary results only after
all paths have settled.

[R32](../../benchmarks/r31/README.md#r32-controller-guard) adds a
preprocessing query for conditional branches with skipped tokens. It uses
the same project options as compilation and returns owned byte ranges for
direct sources. Rust checks the range order and bounds before applying
the active synthesis directive rules. Comment-only branches can still
trigger a conservative rejection.

[R78](../../benchmarks/r78/README.md) adds syntax ranges for selected
assertions. Rust checks guard boundaries before masking any diagnostic.
The adapter checks expanded identifiers across all units for otherwise
unused automatic package functions with sized X/Z return literals.

The [sv2-1.0 release checks](../../benchmarks/r26/README.md) cover
static interfaces, structural wiring, bounded memories, explicit clock
events and two-state masks. See the [compatibility table](../../benchmarks/r26/compatibility.md)
for native and slang results and the four external configurations.

The importer supports multiple source buffers, includes, macro expansion,
selected top, parameter specialization and generate scopes. It handles
the [comparison corpus](../../../docs/synth-rs/TypedRTL.md), including
typed arithmetic, conditional expressions, directional bindings, static
targets, process events, ordered writes, synchronous memory and
initializers. Its limits include 32 hierarchy levels, 16,384 expansions,
128 nested adapter frames and one million records. [R18](../../benchmarks/r18/README.md) expands a
single declared `for` index with evaluable initializer, condition and
step, constant `repeat` counts and fixed `foreach` dimensions. The adapter
retains loop boundaries, local identities, jumps and decision qualifiers
for Rust to check. Include depth is limited to 64. Observable four-state data, unsupported
port forms, delays outside R29, unpacked structs and runtime recursion
are outside the tested profile. Slang compilation errors use `E_SLANG`. Unsupported forms and
validation failures keep their own diagnostic classes.

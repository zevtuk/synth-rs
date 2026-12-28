# R13 multi-file slang projects

Run from the Cargo workspace after installing the [pinned slang library](../../crates/slang-sys/README.md).
Use the [CLI options](../../README.md#selecting-a-frontend) to select source
order, includes, predefines, compilation units and the language edition.

```sh
export SLANG_PREFIX="$PWD/build/install"
cargo build --locked --release -p synth-rs-cli --features slang
cargo test --locked --release -p synth-rs-cli -p rtl-lower --features slang --test pipeline --test project
python3 -B benchmarks/r13/run.py
```

The project consists of `child.sv` followed by `top.sv`. The child includes
`inc/config.svh` twice. Its guard prevents a duplicate module definition.
The nested header defines the inversion macro. Run one configuration by hand
from this directory with

```sh
../../target/release/synth-rs -p "read_verilog child.sv; read_verilog top.sv; synth -frontend slang -top top -I inc -D WIDTH=4 -std 2017 -unit file; bitblast; equiv"
```

## Evidence

[run.py](run.py) repeats the build twice for each width in per-file 2017
and shared-unit 2023 modes. It compares the emitted bytes across all four
builds at each width. It requires UNSAT from bitblast to the mapped design
using the educational library. Icarus checks source, emitted word RTL and
mapped gates against the [bench](tb.sv) for every input.

| Width | Vectors per representation | Rebuilds identical | Mapped SAT |
| --- | ---: | --- | --- |
| 4 | 16 | yes | UNSAT |
| 8 | 256 | yes | UNSAT |

The [Rust test](../../crates/rtl-lower/tests/project.rs) compares each
slang design against direct native lowering of a flat inverter at the
specified width. This checks width selection independently of the header
and macro definitions.

The [CLI regressions](../../crates/cli/tests/pipeline.rs) exercise macro
visibility across files and commands, reversed source order, invalid flags,
missing and recursive headers, ambiguous roots and header-local failures.
A four-state literal in a macro must report the invocation in `second.sv`,
the definition in `inner.svh` and the include chain through `outer.svh`.
No output may be written after rejection.

## Scope

Compilation units are either one per input file or one for the entire
ordered project. Arbitrary unit groups and file-list syntax are outside
R13. File contents loaded by `read_verilog` stay in memory. Keep header
contents, search paths and the working directory stable when reproducing a
build. Compiler and adapter diagnostics can include expansion context.
Later Rust passes retain physical source spans, with expanded tokens
anchored at their use sites.

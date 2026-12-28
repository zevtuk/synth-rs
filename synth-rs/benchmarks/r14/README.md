# R14 package and specialization regression

The first run stopped at the wildcard import in [lanes.sv](lanes.sv#L26)
with `E_UNSUPPORTED: symbol WildcardImport`. Slang now resolves packages,
imports and compile-time declarations before the adapter exports the
selected instances. Both specializations share a module definition.

## Reproduce

From the Cargo workspace, use the [pinned slang library](../../crates/slang-sys/README.md).

```sh
export SLANG_PREFIX="$PWD/build/install"
cargo build --locked --release -p synth-rs-cli --features slang
cargo test --locked --release -p rtl-lower -p synth-rs-cli --features slang --test project --test pipeline
python3 -B benchmarks/r14/run.py
```

Run an individual specialization with

```sh
target/release/synth-rs -p "read_verilog benchmarks/r14/sizes.sv; read_verilog benchmarks/r14/lanes.sv; synth -frontend slang -top top -P D=3; bitblast; equiv"
```

## Source correspondence

[sizes.sv](sizes.sv) defines the packed aliases, default depth and the
address width function. The [module body](lanes.sv#L5) explicitly imports
the function, aliases its type parameter and uses `$bits` to bound the
loop. The local constant function `offset` selects one of two branches
in each iteration. The generated child in [line 17](lanes.sv#L17)
connects bit `i` of the parent input to bit `i` of its output through
an inverter. All other positions pass through. Partial outputs use nets.

| Instance and declaration | Type | Depth | Address bits | Selected child paths relative to instance |
| --- | --- | ---: | ---: | --- |
| [narrow](lanes.sv#L27) | small_t, 3 bits | 1 | 1 | g[0].invert.u |
| [wide](lanes.sv#L28) | large_t, 5 bits | 5 | 3 | g[0].invert.u through g[2].invert.u |
| [wide](lanes.sv#L28) with `-P D=3` | large_t, 5 bits | 3 | 2 | g[0].invert.u through g[1].invert.u |

[The Rust tests](../../crates/rtl-lower/tests/project.rs) inspect the
specialized types, constants, child paths and binding spans before lowering.
They compare both configurations with independently expanded XOR masks and
constant outputs using SAT. A separate signed ascending-range test checks
`$size`, `$low`, `$high`, `$left` and `$right` against explicit expectations.

## Evidence and limits

Both configurations passed all 256 vectors each in [source, word and mapped
simulation](run.py). Icarus 14 ran all three forms locally. The runner uses
Verilator for source compilation if the installed Icarus cannot parse the
type parameter. Both bitblast-to-mapped queries and the independent Rust
reference comparisons returned UNSAT.

Negative tests cover ambiguous imports, a constant function dependency
cycle, invalid child parameters, generate step exhaustion and a runtime
function call. [CLI tests](../../crates/cli/tests/pipeline.rs) check
unknown, duplicate, local, type and out-of-range overrides and command
isolation. Runtime functions remain R19 work. Aggregate types remain R15
work. The native Rust parser still rejects packages.

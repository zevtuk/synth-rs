# R18 procedural control flow

[control.sv](control.sv) is a four-request priority encoder. A descending
`foreach` skips masked requests with `continue` and stops on the highest
eligible bit with `break`. A nested `unique case` and `priority if` select
the grant. The independent [expanded design](expanded.sv) uses muxes.

Run from the Cargo workspace with the optional slang build, Verilator
and Icarus installed.

```sh
export SLANG_PREFIX="$PWD/build/install"
cargo build --locked --release -p synth-rs-cli --features slang
cargo test --locked --release -p rtl-lower --features slang --test control
python3 -B benchmarks/r18/run.py
```

[run.py](run.py) invokes the CLI through technology mapping and checks
the mapped equivalence result. [tb.sv](tb.sv) computes the winner by
scanning in the opposite direction and retaining the last hit. All
1,024 combinations of requests, masks and modes run against source RTL
in Verilator and emitted word, bit and mapped circuits in Icarus.

The [Rust tests](../../crates/rtl-lower/tests/control.rs) compare against
independent native designs with SAT. They cover nested exits, zero trips,
shadowed names, repeated nonblocking updates, read-before-write failures,
overlapping ranges, missing matches and unbounded or excessive loops.
The [coverage matrix](../r12/report.md) also checks a standalone `break`.

## Supported subset

* The adapter expands a single declared `for` index, constant `repeat`
  counts and fixed `foreach` dimensions in declaration order. Runtime
  loop bounds, `while` and `forever` are unsupported. The adapter limits
  expansion to 16,384 steps shared with generate expansion.
* Packed block locals take blocking assignments and support automatic
  initializers. A local must have a definite value before each read.
  Static initialization and retained local state are unsupported.
* Constant labels and simple bounded `case inside` ranges retain source
  priority. Two-state `casez` and `casex` accept exact labels. X/Z and
  wildcard masks remain outside this milestone.
* `unique` requires disjoint arms and coverage, `unique0` requires
  disjointness, and `priority` requires coverage. Unproved obligations
  fail at import or during [path-sensitive case checks](../r31/README.md#r39-path-sensitive-case-checks). A default or final else supplies coverage. See the
  [IR contract](../../../docs/synth-rs/IR_SPEC.md#r18-procedural-control-flow)
  for the conservative checks and resource limits.

The native frontend grammar is unchanged.

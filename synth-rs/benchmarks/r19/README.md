# R19 automatic functions and tasks

[calls.sv](calls.sv) invokes the same automatic task twice with distinct
local values. The first call updates an accumulator and copies back an
output consumed by the second. Exactly one invocation takes the early
return for each input. A continuous assignment also evaluates a nested
function call with two early exits.

The [expanded implementation](expanded.sv) computes the result directly
with muxes and adders. The [Rust tests](../../crates/rtl-lower/tests/calls.rs)
compare the circuits with SAT. Additional cases cover tasks calling tasks,
disjoint output slices, sign extension, input snapshots, reading old
register values on an edge, and returning from a loop or case. Rejection
tests check the call-site line as well as the diagnostic.

[run.py](run.py) builds the word, bit and mapped implementations and
checks the CLI equivalence result. [tb.sv](tb.sv) uses an independent
16-entry lookup table to check all 512 inputs. Verilator runs the source
and Icarus runs the three emitted designs.

Run from the Cargo workspace with slang, Verilator and Icarus installed.

```sh
export SLANG_PREFIX="$PWD/build/install"
cargo build --locked --release -p synth-rs-cli --features slang
cargo test --locked --release -p rtl-lower --features slang --test calls
cargo test --locked --release -p rtl-ir --test process
python3 -B benchmarks/r19/run.py
```

## Supported subset

The optional slang frontend expands automatic packed functions and
zero-time automatic tasks. Functions with only input arguments can be
nested in expressions. A function with writable arguments requires a
direct blocking assignment to a separate target. Output and inout
arguments require disjoint static packed destinations. Input snapshots
may read the same storage used by a destination.

The [call contract](../../../docs/synth-rs/IR_SPEC.md#r19-automatic-calls)
describes evaluation order and the expansion budget. Runtime recursion,
static local state, timing controls, nonlocal writes and reference
arguments are rejected. The native frontend grammar is unchanged.

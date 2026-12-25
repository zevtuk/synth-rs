# synth-rs

**Resuming this project?** Start with the [handoff and verification guide](../docs/synth-rs/RESUME.md), [design decisions](../docs/synth-rs/DESIGN_DECISIONS.md) and [M3 completion notes](../docs/synth-rs/M3_REMAINING.md).

The CLI parses a [SystemVerilog subset](crates/sv-frontend/SUBSET.md),
[elaborates](crates/elaborate/README.md) one top into a flat word netlist
and emits unmapped Verilog for simulation. Optional [bit passes](crates/passes/README.md)
lower words to gates, propagate constants, remove dead logic and share
identical gates. The [comparison API](crates/passes/README.md#comparing-bit-designs-m41m42) builds and evaluates a miter
for two bit designs and encodes the disagreement query as [CNF](crates/passes/README.md#tseitin-cnf-m43m44).
The [CDCL checker](crates/passes/README.md#cdcl-search-and-witness-replay-m47m48)
can prove equivalence for the matched bit boundary or replay a counterexample.
Each bit command requires UNSAT before accepting a new design.
Technology mapping remains future work.

## Running the CLI

From this Cargo workspace with stable Rust on PATH, run

```sh
cargo build --workspace --locked
mkdir -p build
target/debug/synth-rs -p "read_verilog examples/and_gate.sv; synth; stat; write_verilog build/and_gate.v"
target/debug/synth-rs -p "read_verilog crates/elaborate/tests/fixtures/bank.sv; synth -top bank; stat; write_verilog build/bank.v"
target/debug/synth-rs -p "read_verilog examples/datapath.sv; synth; bitblast; write_verilog build/raw.v; const_prop; dce; hashing; stat; equiv; write_verilog build/optimized.v"
```

Load one file per script. Use `synth -top <name>` when it contains multiple
modules. The script language splits statements at semicolons and arguments
at whitespace. Paths with whitespace or semicolons are unsupported.
Before synthesis, `stat` reports source size. After synthesis it also reports
the top, port, signal, word cell and DFF counts.

After `synth`, `bitblast` starts a fresh bit netlist from the retained words.
Run `const_prop`, `dce` and `hashing` individually in the desired order.
These four commands take no arguments. Each successful pass replaces the
active bit result. `stat` includes lowering and the current pass history.
Repeating `bitblast` clears that history. Successful `synth` clears all bit
state. `write_verilog` uses the active bit design when present and the word
design otherwise.

Use `stat` to inspect proof sizes and solver counters. Run `equiv` to
compare the active bits with the latest successful lowering. The check
covers outputs and matched register inputs for arbitrary shared state.
Lowering also checks every word signal against independent symbolic
evaluation. General sequential equivalence remains outside this scope.

`sat_limits 1000000 100000 4000000` sets the default per-query budgets
for decisions, conflicts and learned literals. Change these numbers for
subsequent queries. Exhaustion returns `E_LIMIT` and stops the script.
A mismatch reports a replayed counterexample when SAT finds one.

`write_verilog` requires successful synthesis and an existing output
directory. It validates the IR before rendering, then replaces the destination
via a sibling temporary file. A failed command stops the script. Earlier
successful writes remain in place. The output uses escaped public identifiers,
canonical packed widths, continuous assignments and clocked processes.
See the [IR contracts](../docs/synth-rs/IR_SPEC.md) for semantics.

## Verification

The simulator checks require Icarus Verilog and vvp on PATH.

```sh
cargo test --workspace --locked
cargo test --workspace --locked -- --ignored --nocapture
crates/sv-frontend/tests/regress.sh
scripts/diff_test.sh
```

The CLI harness compares RTL, word, lowered bit and optimized bit simulations
of the AND gate, register controls, arithmetic datapath, mixed combinational
logic and generated bank. It accepts `[source [testbench [top]]]` for
custom runs. The default bench expects the AND gate interface. Each run
must print a line starting with PASS and all four logs must match.
Set `SYNTH_RS` to use a prebuilt binary. The elaboration tests also compare
the two designs against an independent word-cell interpreter. Simulation
covers only the exercised vectors and traces. The harness also requires UNSAT for all four stages and the end-to-end bit comparison.

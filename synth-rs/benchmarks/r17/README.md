# R17 expression and operator coverage

The optional slang frontend expands packed streaming concatenations,
division, remainder and power into existing Typed RTL operations.
See the [operator contract](../../../docs/synth-rs/IR_SPEC.md#r17-packed-operators)
for sizing, guards and expansion costs. Native parsing is unchanged.

Run from the Cargo workspace after installing slang, Verilator and Icarus.

```sh
export SLANG_PREFIX="$PWD/build/install"
cargo build --locked --release -p synth-rs-cli --features slang
cargo test --locked --release -p rtl-lower --features slang --test operators
python3 -B benchmarks/r17/run.py
```

* [operators.sv](operators.sv) combines a signed four-bit dividend with a
  signed three-bit divisor. [tb.sv](tb.sv) checks all 128 input pairs,
  including a zero fallback, minimum divided by minus one, unsigned division
  by three, variable power, shifts through seven, both stream directions,
  reductions, replication and comparisons. Verilator runs the source and
  Icarus runs the emitted word, bit and mapped circuits. The CLI also
  checks equivalence through technology mapping.
* [wide.sv](wide.sv) exercises signed 32-bit boundaries. [run.py](run.py)
  generates 81 input pairs and checks division, remainder, cubing and
  arithmetic right shift against Python integers. This check covers the
  source and word netlist only.
* [Rust tests](../../crates/rtl-lower/tests/operators.rs) use SAT to compare
  signed division, remainder and power with a native 128-row truth table.
  They also check stream padding, constant folding, guard scope, possible
  zero divisors and expansion limits.

The [coverage matrix](../r12/report.md) runs the simulations and CLI proof.
The standalone divide-by-three probe checks all 16 inputs in source and mapped simulation.

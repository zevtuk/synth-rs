# R29 settled combinational observations

[IR contract](../../../docs/synth-rs/IR_SPEC.md#r29-settled-combinational-observations) · [Rust checks](../../crates/rtl-lower/tests/settled.rs) · [Simulation runner](run.py)

Use `-frontend slang -settled` when the observation is the **final binary
value after propagation**. Hold binary inputs stable until every path
settles. The CLI prints this assumption and includes it in emitted Verilog.
The default mode retains the earlier restrictions. Rust clients set
`slang_frontend::Options::settled` and must preserve this assumption when
using the resulting design.

## Reproduce

From the Cargo workspace with the [pinned slang build](../../crates/slang-sys/README.md),
Icarus, vvp and Python 3 installed, run

```sh
export SLANG_PREFIX="$PWD/build/install"
cargo build --release --locked -p synth-rs-cli --features slang
cargo test --release --locked -p rtl-lower --features slang --test settled
python3 -B benchmarks/r29/run.py
target/release/synth-rs -p 'read_liberty examples/techlib/educational.lib; read_verilog benchmarks/r29/settled.sv; synth -frontend slang -settled -top settled; bitblast; aig; techmap; equiv'
```

## Observation rules

The [fixture](settled.sv) computes `(a & 4'bxz11) & 4'b0011`. The outer
AND forces both upper bits low. A later OR forces them high. The result
is `{2'b11, a[1:0]}`. The [importer](../../crates/slang-frontend/src/profile.rs)
tracks which literal positions can affect the result before emitting
binary constants. Only equal-width bitwise AND and OR propagate masks.
A zero on the opposite AND operand or a one on the opposite OR operand
blocks observation. Compute both masks before replacing any digit.
For example, `2'b0x & 2'bx0` is zero. Reject `a & 1'bx` because setting
a to one exposes the unknown. No mask propagates through an intermediate
wire, a cast or a different operator. R24 wildcard patterns retain their
separate comparison semantics.

| Source feature | Settled-mode rule |
|---|---|
| Continuous assignments and supported gates | One literal delay of 0–65,535 source time units. Non-HighZ drive strengths are allowed on a single driver. |
| Net declaration delays, delay tuples, feedback and competing drivers | Rejected. Net declarations retain their original strength restrictions. |
| Processes, wired resolution and inout | Rejected in this mode. Use the original R27 path for wired logic. |
| Translation guards in direct source buffers | Matching standalone `// synthesis`, `// synopsys` or `// pragma` pairs with `translate_off` and `translate_on`. Only the R24 literal diagnostic and blank lines may be hidden. |
| Assumptions and attributes | No full_case or parallel_case assumptions. Only the previously admitted valued src metadata is allowed. |

## Evidence

The [testbench](tb.sv) checks all 32 binary inputs on the timed source,
word, bit, AIG and mapped implementations. Its longest source path has
five delay units. Sampling after six gives the same value in every
implementation. One unit after toggling input bit zero, the source still
shows the previous result while zero-delay hardware already shows the new
result. Two source-only probes distinguish a visible unknown input from
a masked high-impedance input.

Rust tests exhaust the acceptance decision for 512 two-bit four-state
literal pairs across AND and OR. SAT compares the lowered fixture to an
independent native binary expression. The CLI also requires bit-to-mapped
equivalence. Neither proof covers transient glitches, pulse filtering,
physical timing, drive contention or arbitrary four-state inputs.

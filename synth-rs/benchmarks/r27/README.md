# R27 interface expressions and resolved buses

The optional slang frontend now handles explicit modport expressions,
internal bidirectional connections and binary wired logic. These tests
extend the [R26 release](../r26/README.md) separately. The versioned
sv2-1.0 matrix and native frontend are unchanged.

## What happens to a bus

In [buses.sv](buses.sv), two stations contribute to a two-bit request
bus and a two-bit grant bus. The parent contributes a third value to
each. Both stations see the final values, including the other station's
contribution. For inputs `a`, `b` and `c`, the results are

```systemverilog
assign requests = a | b | c;
assign grants   = ~a & ~b & c;
assign seen     = requests ^ {grants[0], grants[1]};
```

The [Rust importer](../../crates/slang-frontend/src/buses.rs) splits each
internal inout into an input carrying the final value and an output for
the local contribution, when present. It redirects whole-net drivers
to individual nets of the declared type and constructs a balanced tree
of bitwise operations. A passive child reads the bus without driving it.
An ordinary wire requires exactly one driver. The same logic applies to
direct net members in bidirectional modports.

[Interface views](../../crates/slang-frontend/src/connectivity.rs) route
the leaves of explicit input expressions through checked member bindings.
Output aliases name direct writable members. No bidirectional port or
multi-driver signal survives into the directed Typed RTL graph.

## Reproduce

Run from the Cargo workspace with the [pinned slang installation](../../crates/slang-sys/README.md),
Verilator, Icarus and Python 3.

```sh
export SLANG_PREFIX="$PWD/build/install"
cargo build --release --locked -p synth-rs-cli --features slang
cargo test --release --locked -p rtl-lower --features slang --test profile
python3 -B benchmarks/r26/run.py 27
target/release/synth-rs -p 'read_liberty examples/techlib/educational.lib; read_verilog benchmarks/r27/buses.sv; synth -frontend slang -top buses; stat; bitblast; aig; techmap; equiv'
```

## Evidence and limitations

The [SAT tests](../../crates/rtl-lower/tests/profile.rs) compare all four
lowered designs with independent native RTL. The [runner](../r26/run.py)
synthesizes the original sources and verifies mapped equivalence for
each. Icarus runs the word, bit and mapped circuits on every binary input.
The table distinguishes the simulation baseline used for each design.

| Design | Simulation baseline | Vectors | Mapped cells | Area |
|---|---|---:|---:|---:|
| [buses](buses.sv) | [Icarus source](tb_buses.sv) | 64 | 12 | 13 |
| [views](views.sv) | [Verilator source](tb_views.sv) | 32 | 6 | 7.5 |
| [computed](computed.sv), top views | [Flat reference](ref_computed.sv) with [views bench](tb_views.sv) | 32 | 6 | 7.5 |
| [shared](shared.sv) | [Flat reference](ref_shared.sv) with [shared bench](tb_shared.sv) | 16 | 2 | 2.5 |

Direct source simulation remains open for two cases. Verilator 5.055
development rejected the XOR expression in the computed modport.
The views fixture places the same XOR on a named interface wire.
For shared, Verilator warned about multiple drivers and failed vector
1, where `a=0` and `b=1` require both readers to observe 1. The
runner labels these two simulations `reference`. Reproduce the simulator
behavior separately with the following commands.

```sh
verilator --lint-only --top-module views benchmarks/r27/computed.sv
verilator --binary --timing -Wno-fatal --top-module tb --Mdir build/r27-shared benchmarks/r27/shared.sv benchmarks/r27/tb_shared.sv
build/r27-shared/Vtb
```

The [contract](../../../docs/synth-rs/IR_SPEC.md#r27-interface-expressions-and-resolved-connections)
covers whole packed nets with matching widths and resolution functions.
Each redirected driver consumes one of the shared 16,384 expansion units.
Tests also cover nested connections, read-only taps, reversed ranges,
declaration assignments, gate drivers and ordinary wires. Negative cases
check floating and mixed buses, loop detection, conflicts, partial writes,
Z data and top-level inout rejection. External pads, analog contention,
strengths, delays, high impedance and user-defined resolution are outside
this two-state model.

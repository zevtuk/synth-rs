# R78 · Diagnostic guards and AXI package integration

The slang frontend synthesizes two more unmodified configurations from
the [R75 archive](../r75/manifest.json). Both use the same AXI package
at revision `5210dd43453c63c596d5bad32c4e751dec1396e3` and the existing
[packed-port wrapper](../r75/axi_probes.sv).

| Top | Source and gate comparisons | Mapped equivalence |
|---|---:|---|
| `axi_response` | All 16 input pairs | UNSAT |
| `axi_increment` | 150 deterministic vectors | UNSAT |

The [reviewed hashes](../r75/updates.json) cover Verilator source outputs,
Icarus gate outputs and structural netlists. The [matrix tests](../r75/test_matrix.py)
also calculate both expected output streams independently. Response priority
from highest to lowest is DECERR, SLVERR, OKAY, EXOKAY. The increment probe
uses four-byte beats, a 16-beat incrementing burst and a 16-bit address.
Beat zero keeps the supplied address. Later beats add four times the beat
number to the aligned address and truncate to 16 bits. Each wrapper input
has one external driver and each output has one combinational producer.
No protocol, address alignment or reset assumptions restrict the proof.

## What changed

The package's wrap-boundary function has an immediate `assume` with an
error action under `// pragma translate_off`. Slang supplies syntax ranges
for complete diagnostics. Rust checks that every active line is accounted
for before masking a guard. A procedural statement leaves a semicolon so
the following assignment cannot accidentally become conditional.
Simulation diagnostics provide no synthesis facts. A [SAT test](../../crates/rtl-lower/tests/diagnostics.rs)
checks the result even for inputs that violate the diagnostic.

After that guard cleared, two unused automatic package functions,
`get_arcache` and `get_awcache`, exposed literal X returns. The new rule
allows a sized unknown return only if the function name occurs solely at
its declaration across all expanded syntax trees. No value is assigned
to those X bits. Even a folded call or an unrelated name collision blocks
the exception. [Frontend tests](../../crates/slang-frontend/tests/directives.rs)
cover escaped and macro-expanded references, hidden assignments, increments,
bare function calls, extra tokens and generate branches.

## Remaining boundaries

- **Preprocessing.** Native still rejects these projects. The new slang
  guard applies to direct sources with exact paired markers and an optional
  `ifndef VERILATOR` wrapper. The AXI remap now stops at the interface
  guard on line 204, which contains user function calls. The CVA6 FIFO
  still stops at line 220. Its assertion macros may expand to UVM calls.
  Neither region has been certified as free of effects.
- **Inout.** Packed input and output probes do not qualify bidirectional
  pads, output-enable polarity, high impedance or contention.
- **Clock crossings.** Both probes are combinational. Removing diagnostic
  properties establishes no clock relation or synchronizer correctness.
- **Four-state behavior.** Observable X/Z and referenced unknown-return
  helpers remain unsupported in the strict profile. The existing settled
  mode has its own independent observability rules.

## Replay

With slang v9.1, Verilator and Icarus installed, run in the Cargo workspace
with a fresh output directory.

```sh
export SLANG_PREFIX="$PWD/build/install"
cargo build --locked --release -p synth-rs-cli --features slang
cargo test --locked --release -p slang-frontend --features slang --test directives
cargo test --locked --release -p rtl-lower --features slang --test diagnostics
python3 -B benchmarks/r75/test_matrix.py
python3 -B benchmarks/r75/run.py build/r78-check --check --skip-stress
```

The stable replay covers 27 configurations, with 9 native and 21 slang
passes. It omits the 256-bit population-count stress case. R77's
Yosys assertion oracle remains separate from source simulation.

# sv2-1.0 release checks

[Compatibility by fixture](compatibility.md) · [Stage report](../r12/report.md) · [IR contract](../../../docs/synth-rs/IR_SPEC.md#r20-interfaces-and-modports) · [Follow-up milestones](../../../docs/synth-rs/CURRICULUM.md#r27--interface-expressions-bidirectional-ports-and-resolved-nets)

This two-state ASIC synthesis profile targets selected IEEE 1800-2017
constructs. Each result applies to a specific top, configuration and library.
The 37 rows measure regression coverage. They cannot measure the fraction
of the SystemVerilog language supported.

The original R26 run passed 9 native and 32 slang fixtures. [R77](../r77/README.md)
adds a native pass for the unchanged `index_write` fixture.

| Frontend | Pass | Elaboration failure | Lowering failure | Mapping failure | Proof failure |
|---|---:|---:|---:|---:|---:|
| Native | 10 | 21 | 2 | 3 | 1 |
| Slang | 32 | 0 | 1 | 3 | 1 |

All 74 outcomes matched, with 42 passes and 32 expected diagnostics.
There are no skipped or untested rows. Both frontends preserve the unsafe
startup counterexample and the teaching library's three register mapping
failures on accumulator, ordering and bank. Slang rejects the ambiguous
dual-edge template. Native reports 20 unsupported constructs, one syntax
error and two unsupported memory cases. The four [external configurations](../r25/README.md)
share one matrix row. Only the FIFO uses an extended target library.

## Reproduce from the Cargo workspace

Use a clean repository checkout with Rust, Python 3, Icarus Verilog,
vvp, Verilator, CMake, Ninja and a C++ toolchain. Follow the
[slang build guide](../../crates/slang-sys/README.md) for prerequisites.
Run the two jobs sequentially or in separate worktrees.

```sh
bash benchmarks/r26/release.sh native
crates/slang-sys/build-slang.sh
export SLANG_PREFIX="$PWD/build/install"
bash benchmarks/r26/release.sh slang
```

The local reference run used Rust 1.101.0, slang v9.1, Python 3.14.4,
Icarus 14.0 (development) and Verilator 5.055 (development).

The [workflow](../../../.github/workflows/rtl-coverage.yml) runs both
jobs. The [release script](release.sh) builds the CLI and examples,
runs all workspace tests including ignored tests and produces logs,
JSON and a stage report in `build/release-native` and `build/release-slang`.
The latter job exercises both frontends. The [audit](audit.py) checks
inventory and source pins, individual stages, case executions, R11 parity
and test coverage floors of 383 and 426. The combined run also checks the
published report and [source-to-port trace](connectivity.txt).
Regenerate the index with `python3 -B benchmarks/r26/index.py > benchmarks/r26/compatibility.md`
after reviewing a scope change.

After the slang build, exercise an individual design or replay the project suite.

```sh
target/release/synth-rs -p 'read_liberty examples/techlib/educational.lib; read_verilog benchmarks/r20/channels.sv; synth -frontend slang -top channels; stat; bitblast; aig; techmap; equiv'
target/release/synth-rs -p 'read_liberty examples/techlib/educational.lib; read_verilog benchmarks/r23/domains.sv; synth -frontend native -top domains; stat; bitblast; aig; techmap; equiv'
python3 -B benchmarks/r26/run.py 20 21 22 23 24 25
```

## Proof boundaries

The [matrix guide](../r12/README.md) describes earlier parity checks and
inline probes. The [project runner](run.py) separately simulates source,
word, bit and mapped designs against testbench expectations and requires
mapped SAT equivalence. A mapped proof compares the circuit against its
bitblast result. It cannot rule out a shared frontend error.

The [Rust tests](../../crates/rtl-lower/tests/profile.rs) add independent
reference circuits and negative controls for R20–R24.

- [Channels](../r20/tb_channels.sv) checks 512 input combinations across
  two lanes with stalls and reset. The flat reference matches four state bits.
- [Wiring](../r21/tb_wiring.sv) checks 256 vectors and all eight gate types.
- [Storage](../r22/tb_store.sv) checks collisions, both byte lanes and three
  registered read policies. The miter matches 80 state bits. The
  [ROM](../r22/tb_rom.sv) checks every address in the [image](../r22/data.hex).
- [Domains](../r23/tb_domains.sv) exercises independent and coincident
  edges. The Rust event model checks 1,024 state and input combinations.
  No physical clock crossing or startup safety follows from this test.
- [Decoder](../r24/tb_decode.sv) checks all 16 binary inputs. Icarus also
  observes X on an unknown input where substituting zero gives false.
  The hardware proof covers binary inputs only.

## Limits

The slang adapter bounds hierarchy depth at 32, nested calls at 32,
adapter frames at 128, includes at 64, expansions at 16,384 and records
at one million. The default bitblast limit is one million bits. R22
one-dimensional register expansion and ROM images are limited to 4,096
bits each. Images allow 64-bit rows and at most 64 KiB of text. R24
case masks permit 14 wildcard positions and 1,048,576 expanded label bits
per pattern. See the compatibility table for per-row exclusions.

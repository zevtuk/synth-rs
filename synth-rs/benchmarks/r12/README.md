# R12 synthesis coverage

[Matrix](matrix.json) · [Generated report](report.md) · [Roadmap](../../../docs/synth-rs/CURRICULUM.md#systemverilog-synthesis-roadmap)

The inventory targets IEEE 1800-2017 RTL for two-state ASIC synthesis.
This is a roadmap inventory of construct families and combinations. It
does not certify language conformance. The edition labels the target.
The R13 project also exercises slang in 2023 mode. Icarus uses `-g2012`.

The [R17 operator fixture](../r17/README.md) checks all small input pairs
through mapping and adds 32-bit boundary simulation at word level.

The [R18 priority encoder](../r18/README.md) checks every request, mask
and mode through mapping and verifies the mapped circuit with SAT.

The [R19 call fixture](../r19/README.md) checks nested functions and
repeated task invocations over all 512 inputs through mapping.

## Reproduce

Run from the Cargo workspace with Icarus, vvp and Python 3 on PATH.
The slang run also requires Verilator and C++ build tools.
Build both binaries in the same configuration before each run.

```sh
cargo build --locked --release -p rtl-lower --examples
cargo build --locked --release -p synth-rs-cli
python3 -B benchmarks/r12/check.py --out build/r12-native

crates/slang-sys/build-slang.sh
export SLANG_PREFIX="$PWD/build/install"
cargo build --locked --release -p rtl-lower --examples --features slang
cargo build --locked --release -p synth-rs-cli --features slang
python3 -B benchmarks/r12/check.py --slang
diff -u benchmarks/r12/report.md build/r12/report.md
```

The [workflow](../../../.github/workflows/rtl-coverage.yml) runs both jobs.
Each output directory contains the parity transcript, `results.json` and
`report.md`. The combined run requires an exact match with the committed
[R11 transcript](../r11/results.txt), including its rejection tests.
The baseline was recorded locally with Cargo 1.101.0, Python 3.14.4,
Icarus 14.0 development and the [pinned slang build](../../crates/slang-sys/README.md).

## Reading the results

Each matrix row names the feature, milestone, fixture, current expected
outcome on each frontend and exclusions. A scalar expectation applies to
both frontends. The same fixture can have different first failures.

- `r11:<top>` selects an existing source and its independent testbench.
  [Parity](../r0/parity.py) compares source, word and bit simulation traces.
  Proof covers direct versus typed native and typed native versus slang
  at the [matched boundaries](../../../docs/synth-rs/TypedRTL.md).
  Startup, arbiter and UART require reset high on the first rising edge.
- `r13:project` and `r14:project` run the [project](../r13/README.md)
  and [specialization](../r14/README.md) regressions. Their proof column covers mapped equivalence. The independent reference
  comparison runs separately in the Rust project test.
- `r15:packet` runs the [packed packet regression](../r15/README.md).
  Verilator simulates the source and Icarus checks word, bit and mapped
  implementations. The Rust packed tests compare against a flat reference.
- `r16:arrays` runs the [fixed array regression](../r16/README.md).
  The source and three emitted forms cover all input combinations. The
  Rust array tests compare signed selectors and ordered writes to muxes.
- Inline modules exercise a specific capability through the
  [stage probe](../../crates/rtl-lower/examples/coverage.rs). Native
  elaboration includes parsing and production of Typed RTL. Native import
  is inapplicable. Slang compiler errors use E_SLANG. Adapter rejections
  count as import failures. Validation calls Design::finish. Lowering
  includes inference. The unsafe startup control must replay a post-reset
  counterexample, which counts as a proof failure.
- Mapping runs the CLI through bitblast, AIG, techmap and mapped SAT
  equivalence against the educational library. Its DFF selection fails for
  accumulator, ordering and bank. Their independent word and bit evidence
  still applies. R11 rows have no mapped simulation claim.
- [R20–R25](../r26/README.md) exercise ten designs with source, word,
  bit and mapped simulation. The subsystem row requires all four R25 tops.
  Passing inline probes check source and mapped results against a testbench.
- A dash indicates no measurement. The sv2-1.0 release requires a fixture
  for every row. Expected diagnostics remain visible even on green CI.

## Extending the matrix

Extend the inventory with an inline module named `probe` or add a
self-checking parity fixture and its reference results. Review any change
in stage or diagnostic before updating the expectation. Keep the expected
failure for unsafe startup. Regenerate and review the combined report,
compatibility index and release pins.

For a negative control, copy the matrix to a temporary file, change the
`casts` expectation to `mapping:E_MAP` and run the checker with
`--matrix <copy>`. It must exit nonzero and report that casts actually
passed. The checked-in matrix stays unchanged.

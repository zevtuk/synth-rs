# R75 · External SystemVerilog compatibility

[Stage matrix and ranked blockers](matrix.md) · [Source pins and configurations](manifest.json) · [Diagnostics and output hashes](reference.json)

All 28 configurations across seven projects elaborated in Verilator with
warnings allowed. Native completed 8 and the slang path completed 19.
Every successful build matched source simulation and passed mapped
equivalence. These are selected design outcomes. The [R26](../r26/README.md)
historical 37-fixture denominator remains separate at 9 native and 32 slang.

[R76](../r76/README.md) subsequently fixed native `mem_port`. The archived
matrix describes the original run. CLI replay applies the reviewed
[updates](updates.json) on top of that baseline.

[R77](../r77/README.md) fixes `lhs_concat_dynamic` on both paths. This row
uses the upstream Yosys assertions as its simulation oracle. The source
field remains null because Icarus evaluates the two changing indices
differently. The R77 replay passed 9 native and 19 slang rows.

[R78](../r78/README.md) adds slang passes for `axi_response` and
`axi_increment`. Source and gate hashes are in [updates.json](updates.json).
The 27 stable rows now have 9 native and 21 slang passes. AXI remap
stops at the interface guard and CVA6 still stops at assertion macros.

[R83](../r83/README.md) qualifies `prim_max_tree` on slang. The stable
replay now passes 9 native and 22 slang rows out of 27. Including the
256-bit stress case gives 10 native and 23 slang passes out of 28.

## Priorities at the R75 baseline

1. **Memory and aggregate lowering (R76).** Start with Yosys `mem_port`.
   A child drives a fixed element of a one-entry unpacked array. Native
   reaches shared lowering and reports a continuous array write. Slang
   maps it to constants and the source and gates both produce 0xA.
   Follow the producer and driver ownership through both IRs before changing
   storage inference. This is a combinational connection with no clock or
   retained state. Test aliases and conflicting drivers explicitly. Keep
   `uut_arrays02` as a read-first, same-address collision control. The
   `MyMem` reset loop and CVA6 FIFO stop earlier, so their memory semantics
   remain unqualified.
2. **Shared language gaps.** Both paths reject Yosys `lhs_concat_dynamic`
   at the indexed destination. Preserve the original index when a simultaneous
   assignment also updates the index variable. Keep the possible-zero
   divisor rejection separate from compound assignment support.
3. **Integration.** Four slang configurations across AXI and CVA6 stop
   at the synth-rs policy for `translate_off`. Three share the same AXI
   package location. Review diagnostic-only guarded regions with negative
   tests for hidden drivers. PicoRV32 stops at `parallel_case`, which needs
   a separate review of priority semantics. These checks run before slang
   compilation. For native, preprocessing (six configurations, four projects)
   and packages (four configurations, two projects) have the widest reach.
   Removing a first blocker can expose others.
4. **Proof capacity.** The OpenTitan maximum tree exhausted the default
   learned-literal budget at bitblast on the slang path. It remains
   unproved. Both paths passed the 16-bit and 256-bit population counts.
   The default 256-bit case illustrates why timeouts need separate tracking.
   Initial 10-second runs stopped during AIG verification. At 90 seconds
   both runs exported gates but timed out in the final equivalence check.
   With 300 seconds allowed and unchanged SAT limits, the two concurrent
   CLI runs completed in 87.08 seconds (native) and 87.74 seconds (slang).
   Their mapped hashes and all 386 observed outputs matched. These times
   illustrate host variability and exclude simulation.

## Method and limitations

The [offline archive](sources.zip) contains unmodified files from pinned
Git trees. Each entry has a SHA-256 in the manifest. Source headers and
project notices were checked for the selected files. sv-tests, Yosys and
PicoRV32 include ISC terms. PULP common_cells, AXI and the CVA6 FIFO
include Solderpad 0.51 terms. OpenTitan includes Apache 2.0 and NOTICE.
CVA6's utility header specifies Apache 2.0 with SHL-2.0. The archive
includes the SHL-2.0 text from the pinned SPDX license list and the Apache
text under opentitan/LICENSE. The local wrappers and educational library
and models are hashed separately.

The manifest selects one top per configuration with upstream defaults.
The local wrappers instantiate a 16-bit population count, exercise two AXI
package functions and connect a 16-bit-address, 32-bit-data AXI remapper.
The complete PicoRV32 top is a control. CVA6 and OpenTitan coverage is
limited to the named components. The full SoCs remain untested.

The runner checks source elaboration with Verilator before invoking
synth-rs. It supplies the listed include paths and defines to Verilator
and the slang path. Native reads the same files directly and rejects
unsupported directives during parsing. The maximum tree uses SYNTHESIS.
No source rewriting, special reset assumptions or raised proof limits
are used. The CLI runs `synth`, `bitblast`, `aig`, `techmap 2`, structural
export and `equiv` under the educational library.

Stage attribution uses CLI trace spans, exit status and reviewed diagnostics.
Native parses files before entering the combined elaboration and typed
builder. Its dynamic-write rejection occurs in that builder. Import on
native includes finishing and validating typed RTL. A slang import rejection
is credited with parsing and elaboration only after compilation and review
of the adapter diagnostic. Unexpected compiler diagnostics require review.
Proof checks occur throughout synthesis. The final mapped proof compares
against bitblast, so source simulation supplies an independent check.

`rejected` denotes a reviewed diagnostic in the reference. `blocked` means
a prerequisite failed. `unknown` denotes solver exhaustion, `timeout` a
wall limit and `untested` an intentionally omitted run. A regression,
changed diagnostic, unexpected success or changed output hash fails replay.
Partial runs record omitted frontend rows as untested.

Icarus or Verilator simulates source RTL and Icarus simulates mapped gates.
[The testbench generator](sim.py) exhausts inputs through eight bits and
uses deterministic boundary, walking-one and random patterns above that.
The clocked memory receives 16 writes before 96 observed cycles including
same-address reads and writes. Unknown outputs fail the check. Finite
vectors cannot establish full RTL equivalence. No PPA claim is made.

## Reproduce

The reference used base `52c07b84` with the R66–R75 workspace changes,
Rust 1.101.0, slang v9.1, Python 3.14.4, Icarus 14.0 development and
Verilator 5.055 development on a Ryzen 9 3900X under WSL2 with 15.6 GiB.
The release CLI SHA-256 was
`7f1b4827d3d8e68583041ca675dc71b47a54fddd93948c374fe7676f437e35af`.

From the Cargo workspace with a [slang installation](../../crates/slang-sys/README.md)
and fresh output directory, run

```sh
export SLANG_PREFIX="$PWD/build/install"
cargo build --locked --release -p synth-rs-cli --features slang
python3 -B benchmarks/r75/run.py build/r75-full --check
python3 -B benchmarks/r75/report.py | diff -u benchmarks/r75/matrix.md -
```

Use `--native` for a native-only binary. CI runs the archive audit and
replays the stable cases with `--skip-stress` to avoid requiring a specific
host speed. For new measurements omit `--check` and inspect `results.json`
and per-case logs before updating the reference. The default process limit
is 90 seconds, with a separate 300-second stress limit for `cc_popcount`.

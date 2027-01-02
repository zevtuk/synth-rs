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
Each bit or AIG transformation requires UNSAT before accepting a new design.
The [technology library API](crates/techlib/README.md) parses and validates
a Liberty subset and checks mapped connectivity. The [cut matcher](crates/passes/README.md#cut-matching-m64)
finds exact cell bindings. [Area-based covering](crates/passes/README.md#combinational-covering-m65m66)
builds and SAT-checks combinational slices. The [Rust mapping pass](crates/passes/README.md#register-mapping-and-mapped-sat-m67m68)
binds register cells and requires a separate SAT proof against the bit design.
The CLI can emit the resulting named cell instances as structural Verilog.

The [AIG builder](crates/ir/src/aig_builder.rs) is available in the Rust
`ir` library. It shares canonical ANDs and prunes unused gates while
retaining register boundary functions. Run `cargo test --locked -p ir --test aig`
for the construction and validation tests. The [verified lift](crates/passes/README.md#verified-bit-to-aig-lifting-m53m54)
converts a bit design with `passes::aig(&bits)`. It returns a graph and
statistics after an M4 SAT proof. The [AIG pass guide](crates/passes/README.md#balancing-and-cuts-m55m56)
covers SAT-checked balancing and cut truth tables for up to four leaves.
[Rewriting and sweeping](crates/passes/README.md#cut-rewriting-and-sat-sweeping-m57m58)
verify local substitutions and check each complete transformed graph.

## Running the CLI

From this Cargo workspace with stable Rust on PATH, run

```sh
cargo build --workspace --locked
mkdir -p build
target/debug/synth-rs -p "read_verilog examples/and_gate.sv; synth; stat; write_verilog build/and_gate.v"
target/debug/synth-rs -p "read_verilog crates/elaborate/tests/fixtures/bank.sv; synth -top bank; stat; write_verilog build/bank.v"
target/debug/synth-rs -p "read_verilog examples/datapath.sv; synth; bitblast; write_verilog build/raw.v; const_prop; dce; hashing; stat; equiv; write_verilog build/optimized.v"
cargo build --release --locked -p synth-rs-cli
target/release/synth-rs -p "read_verilog examples/aig_bench.sv; synth; bitblast; const_prop; dce; hashing; aig; balance; cuts; rewrite; sweep; stat; equiv; write_verilog build/aig.v"
```

Load RTL with `read_verilog` before synthesis. Use `synth -top <name>` to
select a module explicitly. The script language splits statements at semicolons and arguments
at whitespace. Paths with whitespace or semicolons are unsupported.
Before synthesis, `stat` reports source size. After synthesis it also reports
the top, port, signal, word cell and DFF counts.

### Selecting a frontend

Each `synth` command selects its own path. Existing scripts keep the direct
Rust path even in a binary built with slang.

| Command | Path | Source files |
| --- | --- | --- |
| `synth` or `synth -frontend direct` | Native Rust AST to word netlist | One or more |
| `synth -frontend native` | Native Rust AST through [Typed RTL](crates/rtl-lower/README.md) | One or more |
| `synth -frontend slang` | Slang elaboration through the same Typed RTL lowerer | One or more, in read order |

Both Rust modes require `-top` when multiple modules are present. Slang
can infer a unique root. All modes support `-top NAME -assume-reset PORT
high|low` and respect `sat_limits` during memory and reset proofs.
Successful synthesis replaces the previous design and clears downstream
results. An unavailable or unsupported frontend stops the script.

Run native Typed RTL with the ordinary Rust build.

```sh
cargo run --locked -p synth-rs-cli -- -p "read_verilog benchmarks/r0/accumulator.sv; synth -frontend native; bitblast; equiv"
```

To enable slang, build the [pinned library](crates/slang-sys/README.md)
once, then set `SLANG_PREFIX` for Cargo builds.

```sh
crates/slang-sys/build-slang.sh
export SLANG_PREFIX="$PWD/build/install"
cargo build --locked -p synth-rs-cli --features slang
target/debug/synth-rs -p "read_verilog crates/elaborate/tests/fixtures/bank.sv; synth -frontend slang -top bank; bitblast; aig; equiv"
```

For a project, append each source with `read_verilog`. Slang preprocesses
the loaded buffers at synthesis time. Headers are read from disk. For
example, from the Cargo workspace run

```sh
target/debug/synth-rs -p "read_verilog benchmarks/r13/child.sv; read_verilog benchmarks/r13/top.sv; synth -frontend slang -top top -I benchmarks/r13/inc -D WIDTH=8 -unit file -std 2017; bitblast; equiv"
```

| Slang option | Behavior for this synthesis command |
| --- | --- |
| `-I DIR` | Add a header search directory. Repeat in search order. |
| `-D NAME[=VALUE]` | Predefine a macro in each compilation unit. A bare name means 1. Repeat for more definitions. |
| `-P NAME=INTEGER` | Override a top-level integral value parameter. Repeat for distinct names. Use signed 32-bit decimal values that fit the destination. |
| `-unit file` | Default. Start a fresh compilation unit for each loaded file. |
| `-unit single` | Share a compilation unit and macro state in read order. |
| `-std 2017` or `-std 2023` | Select the SystemVerilog language version. The default is 2017. |

Use separate tokens for each option and value. The script reader splits
on whitespace and semicolons. See [R13](benchmarks/r13/README.md) for
project tests and diagnostic examples. [R14](benchmarks/r14/README.md)
shows how to specialize a package-based design with `-P D=3`. Override
type parameters in the SystemVerilog instance declaration.
The [R15 packet](benchmarks/r15/README.md) demonstrates packed structs,
unions, enums, field updates, casts and assignment patterns.
The [R16 array example](benchmarks/r16/README.md) shows array ports,
whole-array copies and indexed writes. Top-level fixed array ports
appear as flat vectors in the emitted netlist.

The [R17 operator example](benchmarks/r17/README.md) covers packed streams,
guarded division and remainder, bounded powers and oversized shifts.
The [R18 priority encoder](benchmarks/r18/README.md) combines a block-local
temporary, `foreach`, early exits and checked decision qualifiers.
The [R19 call example](benchmarks/r19/README.md) exercises nested
automatic functions and repeated tasks with output and inout copy-back.

[R27](benchmarks/r27/README.md) adds explicit modport expressions,
internal inout connections and binary wired AND/OR resolution to the slang
frontend. The linked tests distinguish source and reference simulation.

[R28](benchmarks/r28/README.md) adds separate RAM port clocks, a 4×8
functional macro export and typed startup proofs with repeated
`-assume-domain CLOCK RESET high|low`. The memory schema requires IR 0.3.

[R29](benchmarks/r29/README.md) adds `-frontend slang -settled` for
single-driver combinational logic with masked X/Z literal bits, bounded
delays and explicit drive strengths. Observe binary results only after
all paths have settled.

[P1](benchmarks/COMPARE.md) compares mapped area, depth, runtime and proofs
for four population counts against Yosys and ABC.
[P2](benchmarks/CROSSOVER.md) maps both input graphs with both mappers
to measure how graph generation affects area and depth.
[P3](benchmarks/REDUCTIONS.md) compares the default balanced tree with
`synth -reduction csa31` and `synth -reduction csa63` for unsigned bit sums.

[R30](benchmarks/r30/README.md) exercises a single-cycle RV32I core
through slang and two synthetic targets. It also checks the missing
register cases on both frontends.

[R31](benchmarks/r31/README.md) pins an offline Ibex baseline.
The default CSR, writeback, decoder and compressed decoder pass through mapping.
[R32](benchmarks/r31/README.md#r32-controller-guard) handles
the inactive controller guard. [R34](benchmarks/r31/README.md#r34-membership-expressions)
adds integral `inside` expressions and ranges. [R36](benchmarks/r31/README.md#r36-runtime-case-labels)
adds SAT checks for runtime case labels. The Ibex branch predictor now
maps. [R37](benchmarks/r31/README.md#r37-guarded-loop-indices)
handles constant guards during loop unrolling.
[R38](benchmarks/r31/README.md#r38-independent-register-lanes)
supports independently clocked register lanes and per-lane resets.
The fetch FIFO maps with either reset configuration.
[R39](benchmarks/r31/README.md#r39-path-sensitive-case-checks)
checks case qualifiers under enclosing branch conditions.
[R40](benchmarks/r31/README.md#r40-sequential-case-invariants)
proves instruction-register equality when valid. The pinned Ibex core
passes word synthesis with `-case-reset rst_ni low`. Assert that reset
before execution. Without it, the arbitrary-state check still finds an
overlap at `ibex_id_stage.sv:907`.
[R41](benchmarks/r31/README.md#r41-partitioned-bitblast-proof)
proves the full core's word-to-bit lowering under the default SAT limits
and exports a bit netlist with 1,162 register bits.
[R42](benchmarks/r31/README.md#r42-partitioned-aig-proof)
proves the bit-to-AIG conversion and rechecks the active graph with
`equiv`. The exported core has 36,366 live AND nodes at depth 249.
[R43](benchmarks/r31/README.md#r43-mapped-core-proof)
maps the same core to 34,868 instances in the synthetic extended library
and proves the cover and complete mapped netlist under default SAT limits.
[R44](benchmarks/r31/README.md#r44-full-core-differential-simulation)
compares all 467 output bits against the original core for 512 cycles
at the word, bit, AIG and mapped stages. The trace starts unreset state
at zero and exercises the startup reset, timer handler and debug entry.
[R45](benchmarks/r31/README.md#r45-seeded-full-core-simulation)
adds four reproducible programs with variable memory delays and timer
interrupts. Use `python3 -B benchmarks/r31/run.py --core-seed 45` from the
Cargo workspace to replay one case.
[R46](benchmarks/r31/README.md#r46-ibex-configuration-matrix)
checks 24 Ibex configurations through mapping and differential
simulation. Run `python3 -B benchmarks/r31/run.py --core-matrix` for the
full suite or `--core-config pmp` for the R47 physical memory protection
test. It locks a region and checks that an attempted load traps before
reaching the data bus. R48 adds `--core-config no-m` for `RV32M=0`.
The no-M core passes the case checks without a startup reset assumption.
Its seeded program checks that a multiply traps without writing its
destination register.
[R49](benchmarks/r31/README.md#r49-compound-assignments)
supports blocking arithmetic, bitwise and shift compound assignments
on named integral variables in the slang frontend.
[R50](benchmarks/r31/README.md#r50-fixed-unpacked-array-patterns)
adds fixed unpacked array assignment patterns. Run `--core-config balanced-b`
or `--core-config full-b` to exercise the Ibex RV32B bit-count logic.
[R51](benchmarks/r31/README.md#r51-multiplier-counters-and-debug-triggers)
adds `single-m`, `hpm` and `trigger` for single-cycle multiplication,
hardware performance counters and execution breakpoints.
[R52](benchmarks/r31/README.md#r52-dummy-instructions-secureibex-and-instruction-cache)
adds `dummy`, `secure` and `icache` for dummy instruction insertion,
data-independent timing and instruction cache fills and hits.
[R53](benchmarks/r31/README.md#r53-register-file-and-instruction-cache-ecc)
adds `rf-ecc` and `icache-ecc` with check-bit injection, alert checks
and cache recovery tests.
[R54](benchmarks/r31/README.md#r54-memory-bus-ecc)
adds `mem-ecc` for instruction, load and store response integrity.
The regression checks bus alerts and reads back the trap cause and address.
[R55](benchmarks/r31/README.md#r55-secureibex-with-combined-ecc)
adds `secure-ecc` to exercise SecureIbex with register-file, memory-bus
and instruction-cache ECC enabled together.
[R56](benchmarks/r31/README.md#r56-secure-pipeline)
adds `secure-pipeline` with PMP, dummy instructions, branch prediction
and writeback. The pinned source raises a major internal alert on a
correctly predicted `jal`. The regression reproduces this limitation.
[R57](benchmarks/r31/README.md#r57-secure-pipeline-with-a-branch-target-alu)
adds `secure-target` with prediction disabled and a dedicated branch-target
ALU. The original direct jump runs without a PC alert in this configuration.

[R59](benchmarks/r31/README.md#r59-inferred-clock-gate)
adds explicit `always_latch` inference to the native and slang Typed RTL
paths. [R60](benchmarks/r31/README.md#r60-direct-cache-synthesis)
infers synchronous single-port SRAMs. Both default and cache-enabled
`ibex_top` synthesize directly from the pinned upstream RTL using slang.
The four cache banks preserve 44,032 bits of storage.
[R61](benchmarks/r31/README.md#r61-sram-equivalence)
requires a separate SAT proof of each bank's next contents and registered
read output, alongside the existing logic proofs.
[R62](benchmarks/r31/README.md#r62-latch-and-clock-gate-equivalence)
checks transparent storage and both edges of the gated clock across
consecutive settled samples. Simulation checks the assembled exports
against upstream RTL.
[R63](benchmarks/r31/README.md#r63-storage-mapping) adds
`techmap 2 -storage examples/techlib/storage.cells` for explicit latch,
clock gate and SRAM bindings. Link `examples/techlib/storage.v` alongside
the logic cell models for simulation. Both Ibex tops use this option.
Run `python3 -B benchmarks/r31/run.py --top-config default --top-config icache`.
Add `--top-out build/r63` to keep each verified mapped assembly.

[R64](benchmarks/r64/README.md) maps both configurations to
the pinned IHP SG13G2 standard cells and SRAM macros. Run
`python3 -B benchmarks/r64/qualify.py --out build/r64` to save the
verified hierarchical and flattened assemblies and area inventories.

[R65](benchmarks/r65/README.md) runs OpenSTA on the saved netlists
with SG13G2 timing libraries. Use `python3 -B benchmarks/r65/run.py`.
Both configurations violate the exploratory 20 ns constraints. The
unbuffered clock gate exceeds its load and transition limits.

[R66](benchmarks/r66/README.md) measures wall time through verified export
and separates proof work, mapping and external qualification. Use
`synth-rs --trace -p '...'` for nested spans and worker dependencies.
The existing `--profile` format remains available for individual SAT queries.

[R67](benchmarks/r67/README.md) ranks structural setup and hold risks.
Run `report_paths 20` after `synth`, `bitblast` or `aig` before mapping.
Use `report_paths 20 -depth` for the depth-only comparison. The estimates
are advisory and leave synthesis decisions unchanged.

[R69](benchmarks/r69/README.md) reuses identical local proof constructions
during large AIG lifts. The default prepares them serially. Use
`synth-rs --proof-jobs 4 --memory-mib 64 -p '...'` for bounded parallel
preparation. SAT solving and proof budgets stay ordered.

[R70](benchmarks/r70/README.md) builds and verifies SG13G2 buffer trees for
the Ibex gated clock and one high-fanout data net. Run
`python3 -B benchmarks/r70/qualify_trees.py` on the R64 exports with
OpenSTA 3.2.0. The 20 ns timing target remains open.

[R72](benchmarks/r72/README.md) measured GPU cut evaluation on both Ibex
configurations. CPU execution remains faster across the tested batch sizes.
The CUDA probe is separate from the compiler and requires no build changes.

[R74](benchmarks/r74/README.md) adds optional reuse for explicit `techmap`
commands. Put `--cover-cache DIR` before `-p` to save gate choices in a
trusted local directory. Each run still checks equivalence. Use the
[batch runner](benchmarks/r74/batch.py) for independent builds with a
shared memory budget.

[R75](benchmarks/r75/matrix.md) compares both frontends on 28 external
configurations across seven projects. The [replay guide](benchmarks/r75/README.md)
covers source pins, first blockers, simulation and proof outcomes.

[R76](benchmarks/r76/README.md) supports child outputs connected to fixed
unpacked array elements and bounded runtime reads of structural banks.
The Yosys `mem_port` case now passes on both frontend paths.

[R77](benchmarks/r77/README.md) supports simultaneous packed procedural
writes with bounded dynamic selectors. Both frontends pass the upstream
Yosys assertions for `lhs_concat_dynamic`. Icarus disagrees on the original
source when a destination also changes an index.

[R78](benchmarks/r78/README.md) qualifies two AXI package functions via
slang. Checked diagnostic guards preserve control flow and add no proof
assumptions. Guarded user calls and macro actions remain unsupported.

[R79](benchmarks/r79/README.md) follows both Ibex assemblies through
placement, clock-tree synthesis and detailed signal routing. The
[correlation tables](benchmarks/r79/table.md) compare early endpoint
rankings against OpenSTA and include unresolved timing failures.

The [R80 readiness scorecard](benchmarks/r80/scorecard.md) rates individual
native and slang workloads, verified CPU runs and the isolated CUDA probe.
[Reproduction instructions](benchmarks/r80/README.md) cover the current
Ibex exports and the limits of the earlier physical results.

[R81](benchmarks/r81/README.md) reroutes the R80 assemblies and checks
bounded buffering of reset and data nets. The [comparison](benchmarks/r81/table.md)
and [selection records](benchmarks/r81/decisions.json) preserve regressions
for every routed timing view.

[R82](benchmarks/r82/README.md) checks early path rankings against
routed Ibex and PULP FIFO endpoints. The [results](benchmarks/r82/table.md)
show why peak fanout alone cannot resolve tied register paths.

[R83](benchmarks/r83/README.md) partitions word-to-bit proofs when ordering
comparisons drive mux selectors. The slang path now proves the OpenTitan
maximum tree within the original SAT limits.

The [sv2-1.0 release checks](benchmarks/r26/README.md) cover
static interfaces, structural wiring, bounded memories, explicit clock
events and two-state masks. See the [compatibility table](benchmarks/r26/compatibility.md)
for native and slang results and the four external configurations.

`equiv` checks the active implementation against its own bitblast result.
Use the [migration harness](../docs/synth-rs/TypedRTL.md) to compare
different frontends on the same source.

### Downstream passes

After `synth`, `bitblast` starts a fresh bit netlist from the retained words.
Run `const_prop`, `dce` and `hashing` individually in the desired order.
These four commands take no arguments. Each successful pass replaces the
active bit result. `stat` includes lowering and the current pass history.
Run `aig` to lift the current bits and start a new graph history.

| AIG command | Effect |
|---|---|
| `balance` | Reassociate private AND trees to reduce depth. |
| `cuts [k]` | Report cuts by leaf count for AND roots. The bound defaults to four and accepts 1–4. Size one includes the root itself. |
| `rewrite` | Replace profitable cones after proving each replacement. |
| `sweep` | Merge SAT-proven candidates and report how many were rejected. |

These commands require `aig`. Only `cuts` takes an argument. Repeating
`aig` restarts from the retained bit result. Use `bitblast` to return to
bit mode and clear both histories before running more bit passes.
A successful `synth` clears all derived designs. Before mapping,
`write_verilog` emits the active AIG, bit or word design. AIG Verilog uses two-input ANDs,
literal inversion and the original clocked register boundaries.

Use `stat` to inspect proof sizes and solver counters. Run `equiv` to
compare the active bit, AIG or mapped design with the latest bitblast result or the proved sequential boundary below. The one-step check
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
successful writes remain in place. Unmapped simulation output uses escaped public identifiers,
canonical packed widths, continuous assignments and clocked processes.
See the [IR contracts](../docs/synth-rs/IR_SPEC.md) for semantics.

## Sequential logic and memories

Run these commands after building the release CLI.

```sh
target/release/synth-rs -p "read_verilog examples/feedback.sv; synth; bitblast; normalize_ff; stat; equiv"
target/release/synth-rs -p "read_verilog examples/fsm.sv; synth; bitblast; fsm; onehot; seqcheck 16 reset; stat; equiv"
target/release/synth-rs -p "read_verilog examples/memory.sv; synth; bitblast; stat; equiv"
scripts/sequential_test.sh
```

Use these commands in bit mode before `aig`. To remove registers with
no path to a module output, run `const_prop; dce; prune_state`.
`synth_auto` includes this step for sequential designs. Standalone
`dce` keeps every register. The [P12 results](benchmarks/STATE.md)
include fixed-priority and round-robin arbiter controls.

`normalize_ff` proves feedback-to-enable conversion for arbitrary
matched state. Add `-guarded` to include feedback under one AND or OR.
The enable then includes any condition that forces a load. To compare
total area before adopting this change, use [P13 enable selection](benchmarks/ENABLES.md).
`fsm` reports
the entire eligible 1–4 bit state bank. `onehot [depth]` requires both
induction from synchronous reset and a bounded trace. `seqcheck [depth]
[reset|arbitrary]` compares the current bits with bitblast for 16 edges
by default. It assumes reset after recoding and arbitrary matched state
otherwise. It requires one dedicated clock and excludes async resets.
After pruning, `seqcheck` first proves the state projection and then
compares traces starting at that projected boundary. It still requires
at least one register. Run `prune_state` before any `onehot` recoding.
`equiv` rechecks the sequential relations before checking subsequent passes.
Restart with `bitblast` to discard pruning and recoding.

The [memory wrapper](crates/elaborate/README.md#synchronous-arrays-m7)
lowers during `synth`. See [M7](../docs/synth-rs/M7.md) for examples,
limits, proof assumptions and Icarus results.

## Automatic reduction selection

When automatic selection tries multiple carry architectures, it can evaluate
up to four concurrently. The default uses available parallelism. Use
`synth_auto -jobs 1` to limit memory or when running many designs at once.
A positive `-jobs N` bounds concurrent candidates. The optional positive
`-memory-mib N` sets a scheduling allowance for estimated candidate memory.
For example, `synth_auto -adder auto -jobs 4 -memory-mib 256` admits at
most four trials at once. It always permits one serial trial. Actual RSS
may exceed the estimate. Reset lowering and nested work run serially.
Reports, proofs and tie-breaking retain candidate order. With `--profile`,
worker durations can overlap within a command. See the [R68 budget and
measurements](benchmarks/r68/README.md) and [P5 study](benchmarks/RUNTIME.md).

Use `synth_auto` after loading RTL and a Liberty library. This command
runs the direct frontend and leaves the selected mapped design active.
The ordinary `synth` command still uses balanced reduction by default.

```sh
target/release/synth-rs -p "read_liberty examples/techlib/educational.lib; read_verilog input.sv; synth_auto -top cc_popcount -max-depth 28; stat; write_verilog mapped.v"
```

The command accepts optional `-top NAME`, `-objective area|depth|slack`, `-sdc FILE`,
`-max-area A` and `-max-depth N`. Caps are inclusive. Area uses the
loaded library's units. Depth counts combinational cell levels from
inputs or flip-flop outputs, using each cell output's Boolean dependencies.
It is a structural estimate. Use the timing flow for characterized delays.

The selector elaborates each [reduction strategy](benchmarks/REDUCTIONS.md)
and maps identical word netlists only once per carry architecture.
With SDC, the default is `-adder auto`. For each distinct design with
addition or subtraction at least four bits wide, it measures ripple,
Brent-Kung prefix and hybrid four-bit block carry implementations.
For a mux selecting private sums and differences of the same operands,
it also tests a [shared prefix datapath](benchmarks/SHARING.md). This
candidate uses three-input cuts. The other candidates start with four.
Without SDC the default is ripple. Use `-adder ripple|prefix|hybrid|shared`
to force one architecture or `-adder auto` to compare eligible candidates.
The shared option uses ordinary prefix carry for other operations.
Each trial uses the same optimization passes and SAT limits. If no mapping qualifies, it can
retry one prefix or hybrid mapping with three-input cuts. The retry
uses the closest setup miss within 20% of the clock period and keeps
all area, depth and timing limits. See the [adaptive search results](benchmarks/ADAPTIVE.md).
The selector checks each mapping against that
strategy's bitblast result. If a trial
fails, a proof is inconclusive or no candidate meets both limits, the
command fails without publishing a partial result.

Among feasible candidates the default objective minimizes area, breaking
ties by depth. The depth objective reverses those priorities. Exact ties
favor balanced, then csa31, then csa63. Within a reduction the tie order
is ripple, prefix, hybrid, shared. The winning mapping is retained
without rerunning the mapper.

With `-sdc FILE`, every candidate must have fully constrained timing paths
and at least one timed endpoint. Area and depth objectives try to repair
violations and stop timing repair once setup is met. When several moves
close timing in the same round they favor lower area. The default area
objective then runs [area recovery](benchmarks/TIMING_MAP.md#timing-aware-area-recovery)
on each architecture before selection. When the initial search runs out of
trials on a timing-clean cover, [grouped recovery](benchmarks/GROUP_RECOVERY.md)
tries cheaper substitutions together and splits unsuccessful groups.
Once setup is met, [Liberty-based polarity rewriting](benchmarks/PHASE.md)
can remove inverters by changing a gate and its neighbors together.
The mapper charges the full area of the replacement cells and checks
timing across every endpoint before keeping a rewrite.
The slack objective searches
even after setup is met. The selector excludes negative worst
setup slack before ranking. Use `-objective slack` with `-sdc` to maximize
worst setup slack, breaking ties by area and depth. The winner retains
its constraints for `report_timing` and Verilog annotations. This uses
the existing single-clock pre-layout timing model. It requires a timed
library and a scalar clock port.

```sh
target/release/synth-rs -p "read_liberty examples/techlib/timed.lib; read_verilog examples/timing_remap.sv; synth_auto -objective slack -sdc examples/timing_remap.sdc; report_timing 1"
```

See the [characterized comparison](benchmarks/CHARACTERIZED.md) for
a separate ABC and OpenSTA experiment on the P3 graphs.

### Selection evidence

[Replay the comparison](benchmarks/auto_select.py) with the P3 tools
using `python3 -B benchmarks/auto_select.py build/auto`. The runner checks
all three measured scores against P3, compares the selected netlist hash,
independently measures it with Yosys and runs the source miter and Icarus
count oracle. The four area runs selected csa63 at 32, 64, 128 and 256
bits. At 256 bits the [measured trade-offs](benchmarks/REDUCTIONS.md)
give three different selections.

| Options | Selected | Area | Depth |
|---|---|---:|---:|
| `-objective area` | csa63 | 1,720.75 | 31 |
| `-objective depth` | balanced | 2,131.25 | 26 |
| `-max-depth 28 -max-area 1731` | csa31 | 1,731 | 28 |

## Standard-cell mapping

The [P9 third-party RTL comparison](benchmarks/REAL.md) covers 17 pinned
tops, with separate results for combinational timing and sequential area.
[P10](benchmarks/PARITY.md) verifies all 16 combinational configurations
under the same SAT limits, including the 64-bit Gray decoder.
[P11](benchmarks/PREDECODE.md) shares repeated output terms during timed
area recovery and reduces both area and delay on the 32- and 64-bit
priority encoders.

See the [incremental timing measurements](benchmarks/INCREMENTAL.md),
the [carry architecture results](benchmarks/CARRY.md) for the timed
selector and the [P0 comparison with Yosys/ABC](benchmarks/QOR.md) for verified
area, OpenSTA delay, runtime, memory and coverage across 27 designs.

Run from this workspace after building the release CLI and creating `build/`.
This example maps seven flip-flops with both clock edges, enabled asynchronous
reset and synchronous reset. It checks the generated Verilog with Icarus.

```sh
target/release/synth-rs -p "read_liberty examples/techlib/educational.lib; read_verilog examples/controls.sv; synth; bitblast; const_prop; dce; hashing; aig; balance; rewrite; sweep; techmap; stat; equiv; write_verilog build/controls.v"
iverilog -g2012 -gstrict-expr-width -s tb_controls -o build/controls.vvp build/controls.v examples/techlib/educational.v examples/tb_controls.sv
vvp -N build/controls.vvp
```

- `read_liberty <file>` loads the [documented subset](crates/techlib/README.md).
  Both area-only and [timed](examples/techlib/timed.lib) libraries work.
  The [timing API](crates/techlib/README.md#liberty-timing-subset) evaluates
  individual cell arcs. The [SDC and graph API](crates/techlib/README.md#sdc-and-timing-graph)
  binds constraints and calculates loads on mapped designs in Rust.
  Plain `techmap` optimizes area.
  It can precede or follow RTL loading. The library survives design restarts.
- `read_liberty -comb <file>` loads eligible combinational cells directly
  from a mixed library and prints each excluded cell and reason. See the
  [Nangate results](benchmarks/NLDM.md#direct-mixed-library-import) and
  [supported syntax](crates/techlib/README.md#mixed-library-import).
- `techmap [k]` requires a library and an AIG. It maps the retained graph
  with one to four cut leaves, default four. Repeat it to try another bound.
  A failed cover, structural check or proof leaves the prior result intact.
  After beam pruning, untimed sequential mapping also tries [cut recovery](benchmarks/CUT_RECOVERY.md).
  The replacement must pass both proofs, reduce total area and preserve
  or reduce mapped depth. `stat` reports accepted changes.
- `techmap [k] -infer-enables` compares the original cover with direct
  and guarded enable implementations. It adopts a verified reduction in
  total area and replaces the active bit, AIG and mapped designs together.
  Untimed `synth_auto` includes this search for the default and area
  objectives, subject to any depth cap.
- `techmap [k] -sdc FILE [-max-area A] [-recover-area] [-jobs N] [-memory-mib N]` rematches critical
  cuts to maximize worst setup slack. It first tries [load repair](crates/passes/README.md#timing-driven-rematching)
  for overloaded drivers. Add `-recover-area` to trade spare
  slack for smaller cells. Each passing endpoint must keep meeting its
  deadline. A failing endpoint cannot lose further slack during recovery.
  The optional area cap applies to this command.
  [R71](benchmarks/r71/README.md) adds optional parallel trial scoring.
  Use `-jobs 4 -memory-mib 512` to bound concurrent work. The default is one
  worker. Memory is a reservation estimate. Search budgets stay fixed.
  Complete timing coverage is required. A negative slack result is
  available for inspection with `report_timing`. Use `synth_auto -sdc`
  when publishing a violating mapping must fail.
- `stat` reports both proofs, pruning, instance count, registers and total
  area. Educational areas are illustrative. Pruning can discard cheaper covers.
- `equiv` checks the mapped document and actual library against the original
  bitblast or the proved sequential boundary. `write_verilog` emits named instances, including real tie cells,
  with wire-only aliases for passthroughs and repeated output loads.
  Compile with matching cell models.
- Restart with `aig`, `bitblast` or `synth` before changing a mapped library
  or working on an earlier stage. The CLI never treats a mapped result as an AIG.

## Pre-layout setup timing and area

Native combinational timing supports [two-axis Liberty tables](examples/techlib/nldm.lib)
with input slew and output load. See the [OpenSTA comparison](benchmarks/NLDM.md)
for supported cells, model assumptions and reproduction instructions.

To map directly under constraints, run the following from the Cargo workspace.

```sh
target/release/synth-rs -p "read_liberty examples/techlib/timed.lib; read_verilog examples/timing_remap.sv; synth; bitblast; aig; techmap 4 -sdc examples/timing_remap.sdc -max-area 6; report_area; report_timing 1; equiv"
```

See the [timing mapper](crates/passes/README.md#timing-driven-rematching)
and [OpenSTA and Yosys/ABC comparison](benchmarks/TIMING_MAP.md) for
the search limits and measured area tradeoffs.

Run the [three-input example](examples/timing_remap.sv) with the
[synthetic library](examples/techlib/timed.lib) and
[0.30 ns clock](examples/timing_remap.sdc) from the workspace.

```sh
cargo build --release --locked -p synth-rs-cli
target/release/synth-rs -p "read_liberty examples/techlib/timed.lib; read_verilog examples/timing_remap.sv; synth; bitblast; aig; techmap 2; read_sdc examples/timing_remap.sdc; report_area; report_timing 1; optimize_timing; report_area; report_timing 1; equiv"
scripts/timing_test.sh
```

- `report_area` lists counts, unit and total area by cell type after
  mapping. It works with area-only libraries too.
- `read_sdc <file>` validates the [single-clock subset](crates/techlib/README.md#sdc-and-timing-graph)
  against a timed mapping. A failed load leaves previous constraints
  intact. Repeating `techmap` retains constraints and reruns analysis.
  Restarting with `aig`, `bitblast` or `synth` drops the mapping and SDC.
- `report_timing [n]` displays the worst five checks by default. It
  reports pin delays, loads, arrival, required time and setup slack.
  `VIOLATED` means negative slack. Missing path constraints or no timed
  checks prevent `MET`. Reading a violation is a successful query, so
  scripts can continue to optimization. Inspect the setup status.
- `optimize_timing` compares the incumbent and verified cut covers for
  k=2, 3 and 4 after timing-driven rematching. It maximizes worst setup slack, then minimizes area on
  equal slack. It requires complete timing coverage. Errors in any
  trial leave the original mapping active.
- Constrained `write_verilog` includes normalized constraints in
  `// SDC ` comments. Extract with `sed -n 's|^// SDC ||p' mapped.v > mapped.sdc`.
  The simulator ignores these comments.

The example changes worst slack from −0.092 to +0.048 ns. Results
assume zero wire delay and skew. Hold, parasitics and signoff are outside
the model. See the [M8 notes](../docs/synth-rs/M8.md) for the calculations.

## Verification

The simulator checks require Icarus Verilog and vvp on PATH.

```sh
cargo test --release --workspace --locked -- --include-ignored --nocapture
cargo test --release --locked -p passes --test benchmarks -- --nocapture
crates/sv-frontend/tests/regress.sh
scripts/diff_test.sh
```

The CLI harness runs the same testbench on at least eight forms of each design.
It checks the original RTL, word output, lowered and optimized bits,
and AIG output after each of `aig`, `balance`, `rewrite` and `sweep`.
Every log must match the original and report PASS. The harness also
requires eight stage proofs and direct comparisons from bitblast to
both the optimized bit design and the final AIG. Six fixtures add a ninth
form with mapped cells, requiring cover, mapping and end-to-end proofs.
The bank retains eight forms because the educational library lacks its
required FF combinations. A separate test checks the mapping error.

The default suite covers the AND gate, register controls, arithmetic
datapath, mixed combinational logic, generated bank, port aliases with ties and an exhaustive
[small benchmark](examples/aig_bench.sv). For a custom eight-form run, supply
`[source [testbench [top]]]`. The default bench expects the AND gate
interface. The script builds the release CLI unless `SYNTH_RS` points
to an existing binary. Release mode speeds up the multiplier proofs.
Simulation evidence applies to the exercised vectors and traces.

## Independent handoff checks

Run `scripts/m9_handoff.sh` from this workspace with Yosys, yosys-abc,
Icarus and the [listed build tools](../docs/synth-rs/M9.md#reproduction-and-regression-review)
available. This separate check creates two packages under a fresh
`build/m9.*` directory. It independently compares the exported designs
with the reference RTL, simulates both, and checks that injected faults
are detected. It is separate from the Cargo test count.

Read the [capability matrix and proof assumptions](../docs/synth-rs/M9.md)
before reusing either example. The sequential comparison shares arbitrary
initial Q and checks one transition. The clockless example carries no
timing verdict. Neither package qualifies a production flow.

## Phase 2 benchmarks

Run the [M10 suite](../docs/synth-rs/M10.md) from this directory on Linux.
It needs Python 3.10+, GNU time, GNU timeout and the existing build and
simulation tools. The runner builds the locked release CLI, then runs
each case serially. Measurements and logs go to a new `build/m10.*`
directory. The suite runs separately from Cargo tests.

```sh
python3 -B -m unittest discover -s benchmarks -v
python3 -B benchmarks/run.py --case arbiter_8 --case stream_stage_32 --repeats 1
python3 -B benchmarks/run.py
```

Compare the [baseline JSON](../docs/synth-rs/m10/baseline.json) with
a new run's `results.json`. Check input, library and runner hashes
before comparing performance. Require a passing status for each case.

Use `python3 -B benchmarks/run.py --profile` to collect command times
and nested SAT query statistics. The [sweep breakdown](../docs/synth-rs/M10.md#m105--sweep-cost-breakdown)
includes preparation, replay and class refinement. The
[propagation profile](../docs/synth-rs/M10.md#m107--sat-propagation-profile)
counts watch outcomes by clause width. For an individual script, use
`synth-rs --profile -p '...'`. The [trace format](../docs/synth-rs/M10.md#m103--command-timings)
uses stderr and leaves ordinary proof reports on stdout.

To check the archived [M10 handoff](../docs/synth-rs/M10.md#m1010--handoff)
offline, run `python3 -B benchmarks/audit.py`. To rerun the additional
workloads, run `python3 -B benchmarks/qualify.py` on Linux. It builds
three release binaries in a fresh `build/qualify.*` directory using the
M10 Git snapshot at `5cd4712` and archived sweep and propagation sources. The comparison distinguishes
five successful mappings from two known SAT budget limits. An unexpected
result exits nonzero. Inspect `evidence/results.json` for each verdict.

## M11 tag comparison proofs

Run the [isolated replay](../docs/synth-rs/M11.md) with the same
dependencies as the M10 benchmarks.

```sh
python3 -B benchmarks/tag_proof.py
cargo test --release --locked -p passes --lib tag_tests -- --nocapture --test-threads=1
```

The [production replay](../docs/synth-rs/M11.md#m118--production-tag-proofs)
requires four successful lowerings, all mapped proofs and matching RTL,
bit and mapped simulations. Word designs containing equality or inequality
use complementary gate matches to guide decisions. The Python tests also
validate the original archived failures.

Run `python3 -B benchmarks/tag_search.py` to regenerate the
[conflict and branching study](../docs/synth-rs/M11.md#m113--conflict-and-learned-clause-measurements).
It runs all 40 searches in release mode, including both expensive
limit exits. The CSV and test log go to a fresh `build/tag-search.*`
directory. The Python tests check the archived CSV without rerunning
the solver.

The [M11.5–6 comparison](../docs/synth-rs/M11.md#m115--long-clause-propagation)
covers cached watch partners, learned storage and experimental clause
minimization. Run all 36 searches with
`cargo test --release --locked -p passes --lib tag_tests::learning -- --include-ignored --nocapture --test-threads=1`.

## M11 full regression

The [handoff](../docs/synth-rs/M11.md#m1110--handoff) covers all 16
workloads. From this workspace, check the frozen evidence offline or
rerun the ordinary and profiled suites serially on Linux.

```sh
python3 -B benchmarks/audit_m11.py
python3 -B benchmarks/run.py --extended
python3 -B benchmarks/run.py --extended --profile
```

Each extended run writes a new `build/m11.*` directory. Without
`--extended` the default remains the nine initial cases. Use
`--case tag_match_64` to select a single additional case.

## M12 external RTL

The [compatibility contract](../docs/synth-rs/M12.md) covers 17 upstream
tops. The [manifest](benchmarks/external/manifest.json) pins their
sources, file order, license texts and author notices. Use the bundled
archive for offline checks. Icarus reference elaboration records the
exact commands and diagnostics in a new `build/corpus.*` directory.

```sh
python3 -B benchmarks/corpus.py
python3 -B benchmarks/corpus.py --reference
```

Add `--fetch` to reacquire the pinned Git blobs into a fresh directory
without replacing the checked-in corpus. At the M12 revision, run `python3 -B benchmarks/compat.py` for the
[native assessment](../docs/synth-rs/M12.md#m123--native-compatibility-baseline).
Pass the resulting native.json path to `python3 -B benchmarks/gaps.py`
to run the reduced cases and diagnostic variants separately. The
compiler and corpus must match the supplied native report.

Repeat `read_verilog` before `synth -top NAME` to load multiple files
into a shared compilation unit. Each file must parse independently.
A successful synthesis closes the source list for that session.

Edge-triggered `always` accepts the same register subset as `always_ff`,
including reset-first sensitivity lists. `$clog2` requires a constant.

The [M12 handoff](../docs/synth-rs/M12.md#m1210--regression-and-handoff)
covers nine mappings with 99 stage proofs. Fresh compatibility runs
require Icarus and Yosys. All nine designs passed self-checking
simulations and independent Yosys checks. Six sequential checks are
[bounded](../docs/synth-rs/M12.md#independent-formal-boundary).
Eight tops stopped at unsupported constructs at M12. Run
`python3 -B benchmarks/audit_m12.py` to check the archived evidence
and all 96 M11 regression trials offline.

## M13 generated hardware

[The M13 results](../docs/synth-rs/M13.md) cover 12 mappings on the same
17 tops. Use `python3 -B benchmarks/audit_m13.py` to check the archive
offline. At M13, run `python3 -B benchmarks/m13.py` for a fresh build, mapping,
simulation and formal comparison. This requires Icarus, Yosys with the
Slang plugin, and yosys-abc. It writes to a fresh `build/m13.*` directory.

## M14 reset-qualified synthesis

The [M14 results](../docs/synth-rs/M14.md) cover 14 of the same 17
external designs. For a design with initialized registers, explicitly
state which reset input will be asserted on the first rising clock edge.
For example, from a directory containing the pinned arbiter sources, use
the following script with the CLI on PATH.

```sh
synth-rs -p "read_verilog rtl/priority_encoder.v; read_verilog rtl/arbiter.v; synth -top arbiter -assume-reset rst high; bitblast; stat; write_verilog arbiter_bits.v"
```

Use `low` for an active-low reset. The assumption is required in hardware.
The tool proves equality of all outputs from that edge onward for arbitrary
power-up state. Qualified bit lowering verifies synchronous controls as
data logic before mapping. Without an explicit contract, initialized state
still fails synthesis. Initial blocks remain outside the subset.

Run `python3 -B benchmarks/m14.py` with the M13 tools for fresh simulation
and formal evidence. Run `python3 -B benchmarks/audit_m14.py` offline to
verify the archived results and the 96 regression trials.

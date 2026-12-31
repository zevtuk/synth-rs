# Typed RTL implementation and evidence

[R0 baseline](R0.md) · [Contract](IR_SPEC.md#33-typed-rtl-ir) ·
[Milestones](CURRICULUM.md#typed-rtl-implementation-track) ·
[Shared lowering](../../synth-rs/crates/rtl-lower/README.md) ·
[Slang setup](../../synth-rs/crates/slang-sys/README.md)

R0–R11 are implemented for the synthesis subset below. The [CLI](../../synth-rs/README.md#selecting-a-frontend) defaults to direct
elaboration. Use `synth -frontend native` or, with the optional feature,
`synth -frontend slang` to run the shared lowering path. Both producers
remain available as library APIs. The regression driver compares their
outputs independently of CLI frontend selection.

## What the tests establish

The [driver](../../synth-rs/crates/rtl-lower/examples/parity.rs) selects
one top from the same source bytes with the same parameter defaults and
in-source overrides. R8 compares direct native elaboration with native
Typed RTL. R10 compares native Typed RTL with slang Typed RTL. Each path
must accept the input and produce a validated word netlist.

The [comparison](../../synth-rs/crates/passes/src/equiv/migration.rs)
checks top identity, port order, names, directions, widths and signs.
It independently verifies both bitblasts, then pairs every input bit
and every arbitrary Q bit. State keys are flattened declaration paths
and normalized bit numbers. Memory entries use logical address and bit
number. A missing or ambiguous key fails. The bit boundary checks clock
identity and edge, enable presence, reset kind, polarity and value.
SAT compares outputs and D, enable and reset pins. These are combinational
or one-step results under explicit correspondence. No equivalence claim
follows from a timeout, unknown, unmatched state or unsupported source.

For initialized designs the caller must assert `rst` high on the first
rising edge of `clk`. Each path separately proved startup base,
observation and induction step. This assumption applies only to startup.
The transition comparison still uses arbitrary matched state and inputs.
Memory publication also requires the independent M7 read-first proof.

The [runner](../../synth-rs/benchmarks/r0/parity.py) separately compiles
the original RTL and each producer's emitted word and bit Verilog with
Icarus using strict expression widths. It checks each self-checking bench
and its success transcript. This gives five simulations per positive row
with slang enabled. The original direct CLI simulations remain in R0.

## Regression matrix

Both producers imported and lowered every positive row. Each SAT column
reports the mismatch query. State counts are matched Q bits.

| Top | State | R8 | R10 | Icarus result on all five representations |
| --- | ---: | --- | --- | --- |
| accumulator | 9 | UNSAT | UNSAT | Carry, enable and asynchronous reset gave 256, 256, 0, 0, 0, 1 |
| ports | 0 | UNSAT | UNSAT | 64 vectors through two specializations and nested packed selects |
| lanes | 0 | UNSAT | UNSAT | 16 vectors with partial drivers and loop expansion |
| ordering | 2 | UNSAT | UNSAT | Blocking read, swap and priority gave 01, 10, 01, 00 |
| comb | 0 | UNSAT | UNSAT | 1,024 vectors with mixed signs, dynamic selects and case priority |
| bank | 16 | UNSAT | UNSAT | 385 samples with generated state and both clock edges |
| memory | 72 | UNSAT | UNSAT | 136 reads including 8 old-data collisions |
| startup | 1 | UNSAT | UNSAT | 0 then 1 after the required reset edge |
| casts | 0 | UNSAT | UNSAT | 256 input pairs, signed comparison, wrapping, truncation and extension |
| M14 arbiter | 11 | UNSAT | UNSAT | 769 checks under first-edge reset |
| M14 uart_tx | 35 | UNSAT | UNSAT | 31,245 checks under first-edge reset |

The M14 rows use the pinned external source archive and generated benches.
The two arbiter modules are joined in manifest order into one buffer.
The repository's separate small `benchmarks/arbiter.sv` is a different
design. The [captured transcript](../../synth-rs/benchmarks/r11/results.txt)
also records all rejections. None of these negative cases produced a
netlist or counted toward the positive comparisons.

| Negative fixture | Native | Slang |
| --- | --- | --- |
| unknown, unsupported initial process | E_UNSUPPORTED | E_UNSUPPORTED |
| bad_index | E_WIDTH | E_WIDTH |
| latch | E_LATCH | E_LATCH |
| drivers | E_MULTIDRIVER | E_MULTIDRIVER |
| undriven | E_UNDRIVEN | E_UNDRIVEN |
| cycle | E_LOOP | E_LOOP |
| missing_child | E_HIER | E_SLANG |
| blocking_state | E_STATE | E_STATE |
| bad_cast, cast_target | E_SYNTAX | E_SLANG |
| unqualified | E_RESET | E_RESET |
| unsafe_start, M14 axis_register | E_EQUIV | E_EQUIV |

[Additional tests](../../synth-rs/crates/rtl-lower/tests/migration.rs)
cover `and_gate.sv` after frontend destruction, a shared expression read
across writes, static unpacked wire arrays, sparse lanes, invalid memory
forms, guarded initialization, trailing reset priority and exhausted proof
budgets. The changed-update control replaces `q <= d` with `q <= ~d`
inside an enable. The checker replayed `clk=d=en=q=0` and observed D
equal to 0 on the reference and 1 on the changed implementation.
The pin check includes D when enable is low. Removing the register instead
fails correspondence before the boundary query.

## R11 sign casts

The [failing source](../../synth-rs/benchmarks/r11/casts.sv) originally
stopped at line 3, column 17 with native `E_UNSUPPORTED` on `$signed`.
The initial slang adapter rejected the same call. Explicit sign control
is useful when an unsigned bus carries a signed value. Both producers now
evaluate the argument at its own width before applying the checked
reinterpretation in [section 3.5](IR_SPEC.md#r11-sign-casts).
The [bench](../../synth-rs/benchmarks/r11/tb_casts.sv) independently
computes expected bits. For example, 4'hf plus 4'd1 wraps to zero before
the result is extended to eight bits.

## Reproduce

From the Cargo workspace, run the native checks with Icarus and vvp on PATH.

```sh
cargo test --release --workspace --locked -- --include-ignored
cargo build --locked -p synth-rs-cli
mkdir -p build
python3 -B benchmarks/r0/run.py > build/direct.txt
diff -u benchmarks/r0/baseline.txt build/direct.txt
cargo build --locked -p rtl-lower --example parity
python3 -B benchmarks/r0/parity.py
```

For R9–R11 install the pinned native library and enable the feature.
The extended runner selects the release binary for the M14 workloads.

```sh
crates/slang-sys/build-slang.sh
export SLANG_PREFIX="$PWD/build/install"
cargo test --workspace --locked --release --all-features -- --include-ignored
cargo build --locked --release -p rtl-lower --features slang --example parity
python3 -B benchmarks/r0/parity.py --slang --m14 > build/typed.txt
diff -u benchmarks/r11/results.txt build/typed.txt
cargo test --locked -p rtl-lower --test migration missing_state -- --nocapture
```

## Scope

All eleven positive rows ran on both producers. This evidence covers the
listed designs and assumptions. [R13](../../synth-rs/benchmarks/r13/README.md)
extends the optional importer to ordered source buffers, includes and
macros. [R14](../../synth-rs/benchmarks/r14/README.md) adds package
imports, integral aliases, constant functions and parameter specialization.
[R15](../../synth-rs/benchmarks/r15/README.md) adds packed structs,
equal-width packed unions, enums, integral casts and assignment patterns.
[R16](../../synth-rs/benchmarks/r16/README.md) adds fixed arrays,
array ports, positional copies and checked runtime reads and writes.
[R17](../../synth-rs/benchmarks/r17/README.md) adds packed streams,
guarded division and remainder, bounded powers and two-state case equality.
[R18](../../synth-rs/benchmarks/r18/README.md) adds packed block locals,
bounded loops, early exits, constant case ranges and qualifier checks.
[R19](../../synth-rs/benchmarks/r19/README.md) adds automatic functions
and zero-time tasks with checked copy-back and early returns.
[R27](../../synth-rs/benchmarks/r27/README.md) adds explicit modport expressions,
internal inout connections and binary wired AND/OR resolution to the slang
frontend. The linked tests distinguish source and reference simulation.

[R28](../../synth-rs/benchmarks/r28/README.md) adds separate RAM port clocks, a 4×8
functional macro export and typed startup proofs with repeated
`-assume-domain CLOCK RESET high|low`. The memory schema requires IR 0.3.

[R29](../../synth-rs/benchmarks/r29/README.md) adds `-frontend slang -settled` for
single-driver combinational logic with masked X/Z literal bits, bounded
delays and explicit drive strengths. Observe binary results only after
all paths have settled.

[R30](../../synth-rs/benchmarks/r30/README.md) exercises a single-cycle RV32I core
through slang and two synthetic targets. It also checks the missing
register cases on both frontends.

[R31](../../synth-rs/benchmarks/r31/README.md) pins an offline Ibex baseline.
The default CSR, writeback, decoder and compressed decoder pass through mapping.
[R32](../../synth-rs/benchmarks/r31/README.md#r32-controller-guard) handles
the inactive controller guard. [R34](../../synth-rs/benchmarks/r31/README.md#r34-membership-expressions)
adds integral `inside` expressions and ranges. [R36](../../synth-rs/benchmarks/r31/README.md#r36-runtime-case-labels)
adds SAT checks for runtime case labels. The Ibex branch predictor now
maps. [R37](../../synth-rs/benchmarks/r31/README.md#r37-guarded-loop-indices)
handles constant guards during loop unrolling.
[R38](../../synth-rs/benchmarks/r31/README.md#r38-independent-register-lanes)
supports independently clocked register lanes and per-lane resets.
The fetch FIFO maps with either reset configuration.
[R39](../../synth-rs/benchmarks/r31/README.md#r39-path-sensitive-case-checks)
checks case qualifiers under enclosing branch conditions.
[R40](../../synth-rs/benchmarks/r31/README.md#r40-sequential-case-invariants)
proves instruction-register equality when valid. The pinned Ibex core
passes word synthesis with `-case-reset rst_ni low`. Assert that reset
before execution. Without it, the arbitrary-state check still finds an
overlap at `ibex_id_stage.sv:907`.
[R41](../../synth-rs/benchmarks/r31/README.md#r41-partitioned-bitblast-proof)
proves the full core's word-to-bit lowering under the default SAT limits
and exports a bit netlist with 1,162 register bits.
[R42](../../synth-rs/benchmarks/r31/README.md#r42-partitioned-aig-proof)
proves the bit-to-AIG conversion and rechecks the active graph with
`equiv`. The exported core has 36,366 live AND nodes at depth 249.
[R43](../../synth-rs/benchmarks/r31/README.md#r43-mapped-core-proof)
maps the same core to 34,868 instances in the synthetic extended library
and proves the cover and complete mapped netlist under default SAT limits.
[R44](../../synth-rs/benchmarks/r31/README.md#r44-full-core-differential-simulation)
compares all 467 output bits against the original core for 512 cycles
at the word, bit, AIG and mapped stages. The trace starts unreset state
at zero and exercises the startup reset, timer handler and debug entry.
[R45](../../synth-rs/benchmarks/r31/README.md#r45-seeded-full-core-simulation)
adds four reproducible programs with variable memory delays and timer
interrupts. Use `python3 -B benchmarks/r31/run.py --core-seed 45` from the
Cargo workspace to replay one case.
[R46](../../synth-rs/benchmarks/r31/README.md#r46-ibex-configuration-matrix)
checks 24 Ibex configurations through mapping and differential
simulation. Run `python3 -B benchmarks/r31/run.py --core-matrix` for the
full suite or `--core-config pmp` for the R47 physical memory protection
test. It locks a region and checks that an attempted load traps before
reaching the data bus. R48 adds `--core-config no-m` for `RV32M=0`.
The no-M core passes the case checks without a startup reset assumption.
Its seeded program checks that a multiply traps without writing its
destination register.
[R49](../../synth-rs/benchmarks/r31/README.md#r49-compound-assignments)
supports blocking arithmetic, bitwise and shift compound assignments
on named integral variables in the slang frontend.
[R50](../../synth-rs/benchmarks/r31/README.md#r50-fixed-unpacked-array-patterns)
adds fixed unpacked array assignment patterns. Run `--core-config balanced-b`
or `--core-config full-b` to exercise the Ibex RV32B bit-count logic.
[R51](../../synth-rs/benchmarks/r31/README.md#r51-multiplier-counters-and-debug-triggers)
adds `single-m`, `hpm` and `trigger` for single-cycle multiplication,
hardware performance counters and execution breakpoints.
[R52](../../synth-rs/benchmarks/r31/README.md#r52-dummy-instructions-secureibex-and-instruction-cache)
adds `dummy`, `secure` and `icache` for dummy instruction insertion,
data-independent timing and instruction cache fills and hits.
[R53](../../synth-rs/benchmarks/r31/README.md#r53-register-file-and-instruction-cache-ecc)
adds `rf-ecc` and `icache-ecc` with check-bit injection, alert checks
and cache recovery tests.
[R54](../../synth-rs/benchmarks/r31/README.md#r54-memory-bus-ecc)
adds `mem-ecc` for instruction, load and store response integrity.
The regression checks bus alerts and reads back the trap cause and address.
[R55](../../synth-rs/benchmarks/r31/README.md#r55-secureibex-with-combined-ecc)
adds `secure-ecc` to exercise SecureIbex with register-file, memory-bus
and instruction-cache ECC enabled together.
[R56](../../synth-rs/benchmarks/r31/README.md#r56-secure-pipeline)
adds `secure-pipeline` with PMP, dummy instructions, branch prediction
and writeback. The pinned source raises a major internal alert on a
correctly predicted `jal`. The regression reproduces this limitation.
[R57](../../synth-rs/benchmarks/r31/README.md#r57-secure-pipeline-with-a-branch-target-alu)
adds `secure-target` with prediction disabled and a dedicated branch-target
ALU. The original direct jump runs without a PC alert in this configuration.

[R59](../../synth-rs/benchmarks/r31/README.md#r59-inferred-clock-gate)
adds explicit `always_latch` inference to the native and slang Typed RTL
paths. [R60](../../synth-rs/benchmarks/r31/README.md#r60-direct-cache-synthesis)
infers synchronous single-port SRAMs. Both default and cache-enabled
`ibex_top` synthesize directly from the pinned upstream RTL using slang.
The four cache banks preserve 44,032 bits of storage.
[R61](../../synth-rs/benchmarks/r31/README.md#r61-sram-equivalence)
requires a separate SAT proof of each bank's next contents and registered
read output, alongside the existing logic proofs.
[R62](../../synth-rs/benchmarks/r31/README.md#r62-latch-and-clock-gate-equivalence)
checks transparent storage and both edges of the gated clock across
consecutive settled samples. Simulation checks the assembled exports
against upstream RTL.
[R63](../../synth-rs/benchmarks/r31/README.md#r63-storage-mapping) adds
`techmap 2 -storage examples/techlib/storage.cells` for explicit latch,
clock gate and SRAM bindings. Link `examples/techlib/storage.v` alongside
the logic cell models for simulation. Both Ibex tops use this option.
Run `python3 -B benchmarks/r31/run.py --top-config default --top-config icache`.
Add `--top-out build/r63` to keep each verified mapped assembly.

[R64](../../synth-rs/benchmarks/r64/README.md) maps both configurations to
the pinned IHP SG13G2 standard cells and SRAM macros. Run
`python3 -B benchmarks/r64/qualify.py --out build/r64` to save the
verified hierarchical and flattened assemblies and area inventories.

[R65](../../synth-rs/benchmarks/r65/README.md) runs OpenSTA on the saved netlists
with SG13G2 timing libraries. Use `python3 -B benchmarks/r65/run.py`.
Both configurations violate the exploratory 20 ns constraints. The
unbuffered clock gate exceeds its load and transition limits.

The [sv2-1.0 release checks](../../synth-rs/benchmarks/r26/README.md) cover
static interfaces, structural wiring, bounded memories, explicit clock
events and two-state masks. See the [compatibility table](../../synth-rs/benchmarks/r26/compatibility.md)
for native and slang results and the four external configurations.

Slang compiler messages now name the actual input file, including
in the three E_SLANG examples in the baseline. General SystemVerilog,
arbitrary memory protocols, tagged unions and variable-width slices
remain outside the checked two-state profile. Independent
simulation samples source behavior. Proof between lowered circuits cannot
establish full source-language compliance or detect every shared bug.

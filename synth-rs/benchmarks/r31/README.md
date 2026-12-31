# R31 Ibex synthesis baseline

**The pinned default core passes synthesis and equivalence through technology mapping
with an explicit startup reset.** R40 proves one instruction-register invariant under
`-case-reset rst_ni low`. Without the reset contract the case checker
still finds overlapping arms in
[ibex_id_stage.sv](https://github.com/lowRISC/ibex/blob/35c95d7a1324bcb6cd0a89c4276949301e8b4823/rtl/ibex_id_stage.sv#L907).
This run covers the core module with its external register-file interface.
[R44](#r44-full-core-differential-simulation) and
[R45](#r45-seeded-full-core-simulation) compare each Verilog export with
one directed and four seeded source executions.
[R46](#r46-ibex-configuration-matrix) also checks 23 parameter variants.
[R58](#r58-ibex_top-with-clock-gate-and-ram-models) covers two `ibex_top`
configurations separately. [R59](#r59-inferred-clock-gate) infers the
clock gate in both rows. [R60](#r60-direct-cache-synthesis) also infers
the cache banks from the original top. [R61](#r61-sram-equivalence)
checks the transition of each inferred bank. [R62](#r62-latch-and-clock-gate-equivalence)
checks latch state and gated clock events. [R63](#r63-storage-mapping)
binds the gate and banks to external cells. [R64](../r64/README.md)
qualifies both tops on IHP SG13G2. These regressions make no claim about instruction
retirement or ISA compliance.

Run from the Cargo workspace with the R26 slang build, Verilator 5,
a C++ compiler, Make, Icarus Verilog and Python 3.10 or later.

```sh
export SLANG_PREFIX="$PWD/build/install"
cargo build --release --locked -p synth-rs-cli --features slang
python3 -B benchmarks/r31/run.py
```

## Inputs

The [archive](sources.zip) contains 53 unmodified files from the same
[Ibex revision as R25](https://github.com/lowRISC/ibex/tree/35c95d7a1324bcb6cd0a89c4276949301e8b4823),
including the vendored primitive dependencies, Apache-2.0 license, NOTICE
and CREDITS.md. The runner checks the inventory and every SHA-256 in the
[manifest](manifest.json) before copying files by basename into a temporary
directory. It needs no network. To regenerate the subset, unpack the pinned
revision and run `python3 -B benchmarks/r31/pin.py /path/to/ibex`.

All runs define `SYNTHESIS`, include the extraction directory and use
upstream parameter defaults unless a row specifies overrides. The core
uses the manifest source order. R58 appends the `top_sources` entries.
Individual blocks use `ibex_pkg.sv`, `ibex_cheriot_pkg.sv` and the named
module. Verilator lint warnings are visible and nonfatal. Lint errors fail
the run. Verilator 5.055 reported three UNOPTFLAT warnings on the core.

## Successful block checks

| Default module | Ports | Register bits | Mapped instances |
| --- | ---: | ---: | ---: |
| ibex_branch_predict | 7 | 0 | 340 |
| ibex_fetch_fifo | 15 | 133 | 811 |
| ibex_csr | 6 | 32 | 34 |
| ibex_wb_stage | 40 | 0 | 381 |
| ibex_decoder | 65 | 0 | 2,227 |
| ibex_compressed_decoder | 11 | 13 | 5,570 |

The CSR has active-low asynchronous reset and rising-edge writes.
`WritebackStage` defaults to zero, so the writeback block is combinational.
Each block must return UNSAT at bitblast, AIG construction, cover and
mapping with two-input cuts, default SAT limits and the R30 extended
library. These proofs compare synthesis stages starting at word RTL.

A separate test compares every output of the original SystemVerilog in
Verilator to word, bit and mapped Verilog in Icarus. Each block receives
512 vectors. Inputs up to nine bits are exhaustive. Wider inputs start
with all zeroes and all ones followed by 510 deterministic pseudorandom
inputs. The clocked benches sample after each
rising edge. These samples exercise port combinations independently of
instruction validity. They do not prove source-to-word equivalence.

## R32 controller guard

The [original controller block](https://github.com/lowRISC/ibex/blob/35c95d7a1324bcb6cd0a89c4276949301e8b4823/rtl/ibex_controller.sv#L207-L223)
has a translation guard inside nested preprocessor conditionals. With
`SYNTHESIS` defined, the [reduced guard](guard.sv) passes all four proofs
and all 512 simulation samples as a direct connection. With the macro
absent, the active Synopsys marker still fails in the default profile.
The full core uses the same upstream files and options as R31.

Run the [directive tests](../../crates/slang-frontend/tests/directives.rs)
with `cargo test --locked -p slang-frontend --features slang --test directives`.
They cover nested branches, active hardware rejection, byte offsets,
header definitions and compilation unit boundaries.

## P0 compound subtraction

The pinned core and compressed decoder previously stopped at line 654
of the compressed decoder. Its three decrements update plain variables.
For an untimed blocking `-=` on a named integral variable, the slang
adapter reads that variable at the assignment site and preserves slang's
implicit conversions around the subtraction and its operands. Selected
targets remain unsupported because reevaluating a selector could change
the address. [R49](#r49-compound-assignments) extends this handling to
the other compound operators. Timed writes remain unsupported.

[Decrement](decrement.sv) exercises all 64 input combinations, including
zero wrapping to 31. [Subtract](subtract.sv) covers signed extension,
truncation and reads following blocking writes. Both use the same proof
and simulation checks as the upstream decoder. Negative tests live in
[compound.rs](../../crates/slang-frontend/tests/compound.rs).

## R34 membership expressions

The [fetch-stage expression](https://github.com/lowRISC/ibex/blob/35c95d7a1324bcb6cd0a89c4276949301e8b4823/rtl/ibex_if_stage.sv#L874)
negates membership in a set of two enum values. The [reduction](membership.sv)
now passes synthesis and all four SAT checks. The [range fixture](ranges.sv)
checks all 512 combinations of three three-bit inputs against Verilator,
including runtime bounds and members, signed and reversed ranges, mixed
sets and wildcard patterns. It uses two-state ports because Verilator 5.055
rejects a nonconstant four-state wildcard comparison operand.

The [RTL lowering tests](../../crates/rtl-lower/tests/control.rs) also
compare against explicit reference circuits for open bounds, X/Z masks,
wide ranges and duplicate items. Run them with
`cargo test --locked --release -p rtl-lower --features slang --test control inside_`.

## R36 runtime case labels

The [selection fixture](unique_select.sv) covers every combination of its
four input bits. The upstream branch predictor also passes all four proofs
and 512 source-to-mapped samples. Its decoded offset feeds a PC adder.
Word equivalence uses simulation to guide SAT decisions for decoded
adders while retaining the same miter and proof limits.

The standalone ALU passes its first case at line 79. At line 91,
`multdiv_sel_i` and `adder_op_b_negate` can both be high for unconstrained
inputs. The [overlap fixture](unique_overlap.sv) preserves this failure.

## R37 guarded loop indices

In [ibex_cs_registers.sv](https://github.com/lowRISC/ibex/blob/35c95d7a1324bcb6cd0a89c4276949301e8b4823/rtl/ibex_cs_registers.sv#L1747),
the loop writes bit `i - MHPMCOUNTER_BASE` only when `i` reaches the base.
The importer now selects the live branch before constructing that write.
The [guarded index fixture](guarded_index.sv) uses an eight-bit data input
so all 256 combinations can be checked against the source and a separate
[reference circuit](../../crates/rtl-lower/tests/control.rs).

## R38 independent register lanes

The [reset fixture](reset_lane.sv) exercises the generated register pattern
from [the ID stage](https://github.com/lowRISC/ibex/blob/35c95d7a1324bcb6cd0a89c4276949301e8b4823/rtl/ibex_id_stage.sv#L453).
Each process resets one unpacked element to a distinct constant and
updates it under a separate enable. The [packed fixture](slice.sv)
checks independent bit writes without reset.

The default FIFO leaves address and payload registers unreset. Before
sampling, the testbench clears the address and validity state and pushes
three entries without popping. The packed fixture starts with both enables
asserted for one edge. The [ResetAll wrapper](fifo_reset_all.sv) instead
uses the upstream `ResetAll=1` parameter with no warmup. Both FIFO
configurations map to 811 instances and 133 register bits and pass the
four proofs and 512 samples each.

The [lane tests](../../crates/rtl-lower/tests/packed.rs) exercise separate
clock domains, asynchronous resets between edges, synchronous resets,
signed words, simultaneous sampling and conflicting or incomplete writes.
Run `cargo test --locked --release -p rtl-lower --features slang --test packed`.

## R39 path-sensitive case checks

The [guarded case](guarded_case.sv) enters a `unique case` only when
exactly one of two request bits is high. Outside that branch, the labels
could overlap or both miss. The fixture passes all four proofs and
matches source simulation for all 16 inputs at word, bit and mapped levels. The [control tests](../../crates/rtl-lower/tests/control.rs)
exercise else paths, first-match order, early returns, reset extraction,
blocking assignments and reachable violations.

In the [ID stage](https://github.com/lowRISC/ibex/blob/35c95d7a1324bcb6cd0a89c4276949301e8b4823/rtl/ibex_id_stage.sv#L904-L959),
SAT still finds a simultaneous hit for `lsu_req_dec` and `multdiv_en_dec`
with `instr_executing_spec` asserted and `id_fsm_q == FIRST_CYCLE`.
The two decode paths use separate instruction registers. The [fetch stage](https://github.com/lowRISC/ibex/blob/35c95d7a1324bcb6cd0a89c4276949301e8b4823/rtl/ibex_if_stage.sv#L639-L673)
loads both from the same value. The [upstream assertion](https://github.com/lowRISC/ibex/blob/35c95d7a1324bcb6cd0a89c4276949301e8b4823/rtl/ibex_id_stage.sv#L1307)
expects equality when valid. The [reduction](replicated_decode.sv) shows
why separate Q inputs can still disagree at an arbitrary state boundary.

In a diagnostic run on a temporary copy, adding
`&& (instr_rdata_i == instr_rdata_alu_i)` to the guard at line 904
allowed word synthesis to complete. This changes the design. The pinned
regression keeps the original guard and requires the overlap error when
starting from arbitrary state.

## R40 sequential case invariants

The runner synthesizes the unmodified core twice. With arbitrary initial
state the R39 diagnostic must remain. With the reset contract the command
after the manifest's `read_verilog` steps is

```text
synth -frontend slang -D SYNTHESIS -I . -top ibex_core -case-reset rst_ni low
```

Assert `rst_ni` low and let asynchronous reset settle before execution.
The CLI reports the proved relation and records the assumption in the
emitted Verilog. Icarus elaborates the word netlist with 61 ports, 19,629
word cells and 90 word-level DFFs. These counts describe the word design.
The original single-query bitblast attempt did not finish within 300 seconds.
R41 now checks the bit lowering in partitions.

The proof establishes that `if_stage_i.instr_valid_id_q` implies equality
of `instr_rdata_id_o` and `instr_rdata_alu_id_o` in that instance. Reset
clears validity. A transition from invalid to valid requires the shared
write enable. Both copies sample the same data on the same edge and hold
together. The case path requires validity. The checker uses the resulting
equality only in its proof and leaves the two register banks intact.

The [reduced design](replicated_decode.sv) passes all four synthesis
proofs and 512 simulation samples with `-case-reset rst_n low`. The
[negative tests](../../crates/rtl-lower/tests/invariants.rs) change the
reset value, update, clock, path and labels. Run them with
`cargo test --release --locked -p rtl-lower --features slang --test invariants`.

## R41 partitioned bitblast proof

After the R40 word export the runner executes `bitblast; stat; write_verilog core_bits.sv`.
It requires partition reuse, an UNSAT result and the startup contract in the
export. Icarus elaborates both exported netlists.

| Default core measurement | Result |
| --- | ---: |
| Word signal bits | 312,700 |
| Bit cells | 458,415 |
| Bit wires | 458,891 |
| Register bits | 1,162 |
| Combinational depth | 298 |
| Matched sources | 1,638 |
| Observables including internal bits | 316,131 |
| Word partitions | 19,539 |
| Exact UNSAT cache hits | 17,660 |
| Decisions | 72,034 / 1,000,000 |
| Conflicts | 36,021 / 100,000 |
| Learned literals | 108,165 / 4,000,000 |

The [partition checker](../../crates/passes/src/equiv/word/partition.rs)
uses arbitrary matched Q values. The reset qualification applies to the
source case decision in R40. R42 carries the proof through AIG construction.

Run `cargo test --release --locked -p passes --lib equiv::word::partition`
to check internal faults, register pins, shared budgets and replay of
counterexamples. To exercise the budget on the core, place
`sat_limits 3000 100000 4000000` after synthesis and before bitblast.
Expect `E_LIMIT` and no subsequent bit export.

## R42 partitioned AIG proof

After bitblast the runner executes `aig; stat; write_verilog core_aig.sv; equiv`.
Both construction and the explicit recheck must prove equivalence under
default limits. The runner verifies the startup contract in the export
and elaborates it with Icarus. R43 extends this check to technology mapping.

| Metric | Pinned default core |
| --- | ---: |
| Inputs including arbitrary Q | 1,638 |
| Output bits | 467 |
| Register bits | 1,162 |
| Outputs and register sinks | 3,431 |
| Live AND nodes | 36,366 |
| AND depth | 249 |
| Combinational cells checked per proof | 457,253 |
| Exact UNSAT cache hits | 457,002 |
| Distinct queries solved | 251 |
| Decisions | 1,062 / 1,000,000 |
| Conflicts | 686 / 100,000 |
| Learned literals | 435 / 4,000,000 |

Run `cargo test --release --locked -p passes --lib aig::partition` for
compaction, aliasing, pin faults, shared limits and fallback replay.
To reproduce the decision limit on this pin, insert
`sat_limits 1061 100000 4000000` between `bitblast` and `aig`. The
proof exhausts its budget at cell 410328 and stops before AIG export.

## R43 mapped core proof

The runner loads the R30 `extended.lib` and follows the AIG check with
`techmap 2; stat; write_verilog core_mapped.sv; equiv`. The mapper proves
the combinational cover against the AIG. It then checks the reconstructed
mapped design against bitblast, including all register controls. The
separate `equiv` repeats this comparison from the finished design.
Icarus elaborates the reset-qualified export with `extended.v`.

| Metric | Pinned default core |
| --- | ---: |
| Mapped instances including registers | 34,868 |
| Register bits | 1,162 |
| Mapped wires | 35,344 |
| Area before and after recovery | 42,418.25 → 40,831.5 |
| Depth before and after recovery | 225 → 222 |
| Matched sources | 1,638 |
| Outputs and register sinks | 3,431 |

| SAT work under default limits | Cover | Mapped or explicit recheck |
| --- | ---: | ---: |
| Local queries | 249,128 | 638,718 |
| Exact UNSAT cache hits | 244,373 | 633,734 |
| Decisions | 45,827 | 46,828 |
| Conflicts | 14,162 | 14,795 |
| Learned literals | 9,486 | 9,890 |

To reproduce budget exhaustion on this pin, run
`sat_limits 46827 100000 4000000` after mapping and before `equiv`.
The explicit recheck stops with `E_LIMIT` one decision below the
successful run. The small regressions are available with
`cargo test --release --locked -p passes --lib aig::reduce` and
`cargo test --release --locked -p passes --test mapped reduced_mapped`.

The [reduction](../../crates/passes/src/aig/reduce.rs) normalizes two-input
logic in the proof circuit. The original cell selection and area recovery
algorithms still determine the mapped design. Area uses synthetic library
units and depth counts logic levels. Physical area and timing closure
remain outside this regression.

## R44 full-core differential simulation

The same `python3 -B benchmarks/r31/run.py` command runs the [source driver](core_driver.svh)
under Verilator and [replays the trace](core_sim.py) under Icarus. The
driver supplies a 32-entry register file with hardwired x0, an instruction
ROM and one aligned data word. It stalls instruction and data grants on
different schedules and returns responses one cycle after acceptance.
The cache is disabled in the default configuration. Both RAM ways read zero.

The driver samples all 475 non-clock input bits and 467 output bits after
combinational settling, immediately before each rising edge. Only the
source drives the environment. Each export gets the same recorded inputs
and clock edges, so a faulty request cannot change later stimulus.
The checker compares idle payloads too. Unknowns, missing rows and
differences fail the run. For a known-value mismatch it reports the
export, zero-based cycle, port and both values.

**Startup convention.** Verilator uses `--x-initial 0`. The Icarus
testbench deposits zero once into the 336 bits without reset, using
the unreset register names or the Q variables of DFF and DFFE models.
It checks the count before simulation. The other 826 bits use the
asynchronous reset input. The driver asserts active-low reset during
cycles 0–2, 240–242 and 400–402. Later resets leave unreset core state
under normal RTL control. These initial values apply only to simulation.
R41–R43 still compare arbitrary matched register values.

The program enables timer interrupts, multiplies 7 by 3, stores and
reloads 21, adds 7, takes a branch over an x7 write, executes compressed
NOPs and divides 21 by 3. A timer handler increments x9 and executes
`mret`. A later debug request redirects fetching to the debug halt address.
The runner checks activity and writeback values so an idle or stalled
core cannot pass by matching itself.

| Pinned observation | Result |
| --- | ---: |
| Boot fetches at 0x80 | 3 |
| Accepted instruction fetches | 164 |
| Accepted stores / loads | 8 / 8 |
| Matching samples per export | 512 / 512 |
| Compared output bits across four exports | 956,416 |

This directed execution complements the one-step proofs. It covers one
initial assignment, one program and one bus schedule.

## R45 seeded full-core simulation

The default run keeps R44 and adds four seeds. To reproduce an individual
failure or try other seeds, run from the Cargo workspace after the same
release build. The option is repeatable and accepts decimal integers.

```sh
python3 -B benchmarks/r31/run.py --core-seed 45
python3 -B benchmarks/r31/run.py --core-seed 0 --core-seed 1045
```

With explicit seeds, the runner synthesizes and proves the pinned core,
then simulates only the requested cases. Run without options for the
directed case, all default seeds, the expected diagnostics and the block
regressions. The runner compiles each model once and starts a fresh
simulator process for each trace. The log names each case. A mismatch
reports the export, seed, cycle, port and differing values.

The [generator](core_program.py) uses a separate Python random stream per
seed. The driver retains the boot sequence, timer handler and R44
initialization convention. Seeded runs assert reset for cycles 0–2,
then run without debug entry or further reset. Each program computes
nine words using chains of integer arithmetic, multiply, shifts and
bitwise operations. It stores them at distinct aligned addresses in a
16-word memory, reloads them in shuffled order, exercises branches and
accumulates an XOR in x10. Writing 1 to x11 marks completion.

Each bus allows one outstanding request and may grant a new request
on a response cycle. The seed selects grant stalls and response delays
of one to four cycles independently for each bus. Two timer requests
remain asserted until the handler increments x9. The runner checks
grant and response timing, handler writes, the sequence of program
register writes and all memory transfers against the generated case
before replaying the recorded source inputs.

| Seed | Timer assertion cycles | Program writes | Stores / loads | Completion cycle |
| ---: | --- | ---: | ---: | ---: |
| 45 | 106, 270 | 75 | 9 / 9 | 340 |
| 1045 | 118, 266 | 82 | 9 / 9 | 369 |
| 2045 | 128, 282 | 75 | 9 / 9 | 335 |
| 3045 | 109, 237 | 74 | 9 / 9 | 338 |

Cycles are zero-based. Program write counts exclude x0, the x8 boot
scratch register and the x9 handler counter. The four seeds add 2,048
cycles per export. Including R44, the runner checks 4,782,080 output bits
across the four exports. Coverage is limited to these programs, schedules
and initial values.

## R46 Ibex configuration matrix

Run from the Cargo workspace with the release CLI built as above.

```sh
python3 -B benchmarks/r31/run.py --core-matrix
python3 -B benchmarks/r31/run.py --core-config predictor --core-config writeback-target
python3 -B benchmarks/r31/run.py --core-config rv32e --core-seed 45
```

The matrix includes the ordinary R31 suite and 23 additional rows.
Without options the runner retains the default core and block suite. Select one or more rows
with `--core-config` to skip unrelated checks. Repeat `--core-seed` to
replace the standard traces with selected programs.

[Each configuration](core_config.py) supplies both the slang `-P` values
and the source instance's SystemVerilog parameter bindings. Each run
uses a fresh directory. The CLI must prove bitblast, AIG construction,
the combinational cover and the assembled mapped netlist. It also
rechecks the active AIG and mapped design with `equiv`. The runner
checks all 61 ports and the expected register counts. The 23 rows
using `-case-reset` require the induction report and startup contract
on each export. The no-M row must pass without the assumption.

| Row | Overrides | Word DFFs | Register bits | Unreset bits | Live ANDs | Mapped instances | Area |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: |
| default | None | 90 | 1,162 | 336 | 36,366 | 34,868 | 40,831.5 |
| branch-target | BranchTargetALU=1 | 89 | 1,161 | 336 | 36,722 | 35,103 | 41,141.25 |
| predictor | BranchPredictor=1 | 95 | 1,229 | 402 | 37,264 | 35,784 | 42,027 |
| pmp | PMPEnable=1 | 99 | 1,317 | 336 | 44,423 | 41,398 | 48,842.25 |
| balanced-b | RV32B=1 (RV32BBalanced) | 90 | 1,162 | 336 | 40,061 | 38,251 | 44,654.5 |
| full-b | RV32B=2 (RV32BFull) | 90 | 1,162 | 336 | 44,364 | 41,554 | 48,592.25 |
| rv32e | RV32E=1 | 90 | 1,162 | 336 | 36,422 | 34,906 | 40,882.25 |
| no-m | RV32M=0 (RV32MNone) | 84 | 1,087 | 336 | 25,780 | 26,276 | 31,619.5 |
| slow-m | RV32M=1 (RV32MSlow) | 89 | 1,162 | 336 | 32,614 | 33,160 | 39,189 |
| dummy | DummyInstructions=1 | 94 | 1,232 | 336 | 36,888 | 35,384 | 41,656 |
| secure | SecureIbex=1 | 92 | 1,164 | 336 | 36,642 | 35,030 | 41,060.25 |
| icache | ICache=1 | 156 | 1,547 | 639 | 41,320 | 40,154 | 47,992 |
| mem-ecc | MemECC=1 | 92 | 1,195 | 336 | 37,596 | 35,694 | 41,997.25 |
| rf-ecc | RegFileECC=1, RegFileDataWidth=39, RegFileCapEccWidth=42 | 90 | 1,162 | 336 | 37,233 | 35,189 | 41,422.25 |
| icache-ecc | ICache=1, ICacheECC=1, BusSizeECC=39, TagSizeECC=28, LineSizeECC=78 | 160 | 1,566 | 657 | 43,064 | 41,074 | 49,223.5 |
| secure-ecc | Combined secure, mem-ecc, rf-ecc and icache-ecc overrides | 164 | 1,601 | 657 | 45,438 | 42,397 | 51,205 |
| secure-pipeline | secure-ecc plus PMPEnable=1, DummyInstructions=1, BranchPredictor=1, WritebackStage=1 | 198 | 2,041 | 869 | 55,594 | 51,041 | 62,529 |
| secure-target | secure-pipeline with BranchPredictor=0, BranchTargetALU=1 | 193 | 1,974 | 803 | 55,175 | 50,432 | 61,727 |
| single-m | RV32M=3 (RV32MSingleCycle) | 90 | 1,161 | 336 | 42,310 | 38,136 | 45,470.75 |
| hpm | MHPMCounterNum=4 | 94 | 1,330 | 336 | 39,130 | 37,655 | 44,308.5 |
| trigger | DbgTriggerEn=1 | 93 | 1,196 | 336 | 36,673 | 35,183 | 41,294.75 |
| reset-all | ResetAll=1 | 90 | 1,162 | 0 | 36,366 | 34,870 | 41,001.5 |
| writeback | WritebackStage=1 | 105 | 1,309 | 481 | 37,199 | 35,808 | 42,357 |
| writeback-target | WritebackStage=1, BranchTargetALU=1 | 104 | 1,308 | 481 | 37,555 | 36,037 | 42,663.75 |

Area is in synthetic `extended` library units with `techmap 2`. Each
configuration is compared with its own source, since changing pipeline
or branch options can change cycle timing. The default runs R44 and all
four R45 seeds. Every variant runs a directed program and seed 45.
All four cache ECC rows also run seed 1. R53 through R55 contribute
twelve fault traces. R56 and R57 each add six more. R56 also runs a
predicted JAL regression. The matrix has 61 traces of 512 cycles and
19 of 768 cycles, giving 89,110,528 output-bit comparisons across the
four exports.

The RV32E program attempts to write x16 after the completion marker.
The checker requires a fetch at the exception vector and rejects an x16 write.

The R44 initialization policy applies separately to each row. With
`ResetAll=1` there are no unreset bits to initialize. The two instruction
registers now share the startup reset and reset value. The R40 proof
checks both controls and retains its original guard and load obligations.

## R47 physical memory protection

Run `python3 -B benchmarks/r31/run.py --core-config pmp` for the pinned
four-region core with `PMPEnable=1` and zero granularity parameter.
Each configuration word combines a procedurally assigned mode with
continuously assigned lock and permission fields. Generated comparators
also assign individual match bits in separate combinational processes.

The seeded program sets `pmpaddr0` to 16 and writes `0x90` to `pmpcfg0`.
This locks a four-byte region at address `0x40` with no permissions.
The checker requires the configuration readback, then checks that a
machine-mode load after the completion marker produces no data request
or destination write and causes a fetch at the exception vector.
This covers one denied access. Other PMP modes and privilege transitions
are outside this test.

## R48 Ibex without multiply or divide

Run `python3 -B benchmarks/r31/run.py --core-config no-m`. With `RV32M=0`
Ibex omits the multiply/divide unit and drives `multdiv_sel` low.
Undriven result, valid and operand wires feed inactive paths, including
the ALU's case selections. The typed lowering removes those dependencies
before publishing a fully driven word netlist. This configuration also
passes the decoder case checks without `-case-reset`. The differential
simulations still use R44's startup sequence and initialization policy.

The directed loop substitutes two immediate additions for multiply and
divide to preserve the register and memory checks. The seeded program
excludes multiply from its arithmetic chains. After the completion marker
it executes `mul x14,x1,x2`. The checker requires an exception vector
fetch and rejects any unexpected register write. With seed 45 the marker
arrives at cycle 335 and the vector fetch at cycle 341.

## R49 compound assignments

The slang adapter handles blocking arithmetic, bitwise and shift updates
on named integral variables. Each update reads the latest blocking value.
Slang supplies the operand conversions, result type and conversion back
to the target. Division and remainder still require a proven nonzero
divisor. The [operator tests](../../crates/rtl-lower/tests/operators.rs)
compare each of the twelve compound operators with its expanded assignment.

The standard runner includes two additional combinational checks.

| Fixture | Coverage | Mapped instances |
| --- | --- | ---: |
| [compound](compound.sv) | All 512 combinations of two signed operands and a shift count, including narrowing and conditional updates | 179 |
| [spread](spread.sv) | 512 vectors through the five successive 32-bit shift and OR updates used for the Ibex zero-count mask | 133 |

Both use the block proofs and source, word, bit and mapped simulations
described above. Both RV32B variants use these updates at
`ibex_alu.sv:364–368` before the R50 array initialization.

## R50 fixed unpacked array patterns

Run both configurations from the Cargo workspace.

```sh
python3 -B benchmarks/r31/run.py --core-config balanced-b --core-config full-b
```

The pinned Ibex ALU sets all 32 six-bit entries of `bitcnt_partial`
with `'{default: '0}` at `ibex_alu.sv:422`. Later blocking assignments
build partial sums in the same array. The [array fixture](array_pattern.sv)
also exercises descending keys, default values, repeated groups, nested
patterns and conditional updates. Its seven input bits give 128 distinct
combinations across 512 samples. The mapped fixture uses 26 instances.

The two RV32B rows use the same reset qualification, stage proofs and
four exports as the default. In the seeded program, both cores execute
`clz`, `ctz` and `cpop` on `0x2f0` and zero. The source checker expects
22, 4 and 5 for the first operand and 32, 32 and 0 for zero. Full also
executes `clmul` on `0x2f0` and 3 and checks the result against
`0x2f0 ^ (0x2f0 << 1)`. This tests selected instructions in each variant
and does not establish complete RV32B compliance.

## R51 multiplier, counters and debug triggers

Run these three configurations from the Cargo workspace.

```sh
python3 -B benchmarks/r31/run.py --core-config single-m --core-config hpm --core-config trigger
```

Use the standard traces to include both the directed and seeded checks.
Each configuration uses the R44 initialization and the R40 startup reset
contract. Each export replays the inputs recorded from its own source.

- **Single-cycle multiply.** The directed loop writes 3 to x2 at cycle 17
  and the product 21 to x3 at cycle 18. The checker requires adjacent
  writes. The seeded program uses the bit patterns for −2 and −3 to
  distinguish `mul`, `mulh`, `mulhsu` and `mulhu`. The low product is 6.
  The three high words are 0, `0xfffffffe` and `0xfffffffb`. The single-cycle
  requirement applies to the low product.
- **Performance counters.** Four 40-bit event counters are present. The
  seeded program sets the low word of the load counter to all ones, runs
  nine stores and nine loads, then inhibits counting and performs one more
  load. It expects load count `0x1_00000008` and store count 9. Writing all
  ones to the high words of counters 3 and 4 must read back as `0xff`.
- **Debug trigger.** The directed test requests debug during cycles 249–261.
  The handler reads the halt cause, programs an execution breakpoint at
  `0x100` and returns to `0xfc`. The instruction there writes x15. The
  checker requires a second debug entry with cause 2 and saved PC `0x100`.
  A write to x16 by the instruction at the breakpoint fails the test.

The single-cycle multiplier also exercises an R42 proof case where the
mux data input is itself an AND of the other data input and selector.
The [partition checker](../../crates/passes/src/aig/partition.rs) uses
the shared definition in both expressions. Its regression checks the
local proof directly and requires a mismatch after swapping the inputs.

## R52 dummy instructions, SecureIbex and instruction cache

Run the three rows independently of the rest of the matrix.

```sh
python3 -B benchmarks/r31/run.py --core-config dummy --core-config secure --core-config icache
```

The archive adds the upstream cache module and core description, generic
buffer and six inverted SECDED encoders and decoders at the R31 revision.
Each row changes one parameter and retains the R40 startup contract.

- **Dummy instructions.** The directed program leaves insertion disabled.
  The seeded program writes `0x35` to `secureseed`, sets `cpuctrlsts` to
  `0x3c`, then clears it after the workload. Both control values must read
  back. The ID and WB dummy markers must agree in this two-stage core.
  Seed 45 has eight marked cycles, including stalls. A marked cycle may
  only write x0.
- **SecureIbex.** The seeded program enables data-independent timing and
  reads back bit 1 of `cpuctrlsts`. All three alert outputs must stay low
  outside reset on both traces. This checks normal operation of the core.
  It does not establish timing independence, fault coverage or lockstep.
- **Instruction cache.** The seeded driver supplies a valid key indication
  from cycle 5 and models two ways of synchronous RAM with 256 sets,
  22-bit tags and 64-bit lines. The checker requires a key request and
  invalidation of every set in both ways. The program enables the cache,
  reads back `0x101` and counts down from eight. The checker requires
  repeated valid tag matches with the expected instruction line and
  checks every decrement. The four exports replay recorded RAM inputs.
  Cache ECC and scrambling are outside this test.

## R53 register-file and instruction-cache ECC

Run both rows with their standard clean and fault traces.

```sh
python3 -B benchmarks/r31/run.py --core-config rf-ecc --core-config icache-ecc
```

Both use the R40 startup contract and the R52 archive. The source driver
stores the actual encoded words. The [ECC checker](core_ecc.py) computes
inverted SECDED parity independently using the pinned primitive masks.
It checks writes before extracting payloads for the R44 and R45 checks.
Each replay compares all output bits, including check bits and alerts.
All three alerts must stay low outside reset on clean traces.

- **Register file.** The 39-bit data and 42-bit capability ports give
  503 non-clock inputs and 481 outputs. Registers start with the encoded
  zero word. The directed fault trace flips bit 38 on port A while reading
  x1 for the multiply. The checker requires exactly one major internal
  alert on that cycle. The payload remains 7. This core configuration
  leaves CHERIoT disabled and does not check capability ECC.
- **Instruction cache.** Each way holds 28-bit tags and two 39-bit words
  per line, giving 515 non-clock inputs and 487 outputs. Seeds 45 and 1
  put the countdown instruction in the high and low banks respectively.
  Each runs clean and with one flipped check bit on the first cached read
  of that instruction. The checker requires a single minor alert on the
  corrupted response, invalidation of that way at the same index, refill
  and repeated valid hits. The rejected read contributes no hit. Both
  executions must finish with the expected writes and bus transfers.

Selecting custom seeds replaces the standard traces, including the
directed register fault. The tests cover single check-bit faults on
these paths. They do not establish exhaustive fault coverage, correction
of register payload errors or protection of external memory buses.

## R54 memory-bus ECC

Run the standard traces from the Cargo workspace.

```sh
python3 -B benchmarks/r31/run.py --core-config mem-ecc
```

Setting `MemECC=1` makes `MemDataWidth` default to 39. The core has 489
non-clock input bits and 474 output bits. The [driver](core_driver.svh)
encodes ROM words and initial memory with the pinned inverted SECDED
encoder and stores the full codeword from each store. The [checker](core_ecc.py)
independently computes parity on store requests and valid responses.
The clean directed and seeded tests require quiet alerts. Each export
replays the original 39-bit bus values, including any injected fault.

Three additional directed runs flip bit 38 on exactly one response.
Each must raise only `alert_major_bus_o` on that response cycle. The
handlers read the following CSR pairs into x12 and x13 before reset.

| Response | Vector | Cause | Address | Additional check |
| --- | --- | --- | --- | --- |
| Fetch of `mul x3,x1,x2` | `0x00` | `mcause=1` | `mepc=0x98` | No x3 write |
| Load of 21 | `0x7c` | `mncause=0xffffffe0` | `mnval=0x0c` | No x4 write |
| Store acknowledgement | `0x7c` | `mncause=0xffffffe0` | `mnval=0x0c` | Response belongs to the accepted store |

The fetch causes an instruction access exception. Both data errors cause
an internal non-maskable interrupt. The store has already been accepted
when its acknowledgement fails. This test makes no rollback assumption.
The tests cover aligned word accesses and single check-bit errors.
Using `--core-seed` selects clean seeded programs only.

## R55 SecureIbex with combined ECC

Run the combined configuration from the Cargo workspace.

```sh
python3 -B benchmarks/r31/run.py --core-config secure-ecc
```

The [configuration](core_config.py) combines the exact overrides of
`secure`, `mem-ecc`, `rf-ecc` and `icache-ecc`. The core has 557 non-clock
input bits and 508 output bits. All four exports replay nine traces
under the R40 startup reset contract.

| Program | Clean runs | Separate single-fault runs | Required alert |
| --- | ---: | --- | --- |
| Directed | 1 | Register read | Major internal |
| Same directed program with trap handlers | — | Fetch, load, store acknowledgement | Major bus |
| Seed 45 | 1 | High cache bank | Minor |
| Seed 1 | 1 | Low cache bank | Minor |

The seeded programs read `cpuctrlsts` as `0x102` after enabling
data-independent timing with a valid cache key. Setting the cache enable
bit must preserve both flags and return `0x103`. The cache tests require
invalidation, refill, repeated hits and correct program completion.
The bus tests check the R54 trap values after verifying register parity.

The [checker](core_ecc.py) checks every enabled interface on each trace.
It matches the observed corruption to the requested fault and requires
exactly one alert on the corresponding cycle. Clean runs require all
alerts to stay low outside reset. Selecting `--core-seed` runs clean and
cache-fault traces for each selected seed and omits the directed cases.

These checks cover the core with external storage models. They do not
cover concurrent faults, lockstep, CHERIoT capability ECC or cache
scrambling.

## R56 secure pipeline

**Known upstream issue.** The pinned Ibex source asserts
`alert_major_internal_o` during a correctly predicted direct jump.
The exports must reproduce this behavior. Successful synthesis and
equivalence do not establish that the configuration is production ready.

```sh
python3 -B benchmarks/r31/run.py --core-config secure-pipeline
```

The row adds `PMPEnable`, `DummyInstructions`, `BranchPredictor` and
`WritebackStage` to R55. It uses the same R40 reset contract, 557
non-clock input bits and 508 output bits. The longer program and stalls
during dummy insertion require more than 512 cycles. Each export replays
ten 768-cycle traces.

- The directed program runs clean and with separate register, fetch,
  load and store response faults. It uses indirect jumps for the main
  loop and trap handlers. The R53 and R54 alert and trap checks apply.
- Seeds 45 and 1 run clean and with a cache error in opposite banks.
  The program reads `cpuctrlsts` as `0x102`, `0x13e`, `0x102` and `0x103`.
  Data-independent timing stays enabled while dummy insertion is enabled
  and disabled and the cache turns on. The driver checks that writeback
  captures the ID dummy marker on `en_wb` and holds it during stalls.
  Dummy instructions cannot write nonzero registers. The source must
  signal a misprediction on the final backward countdown branch. The
  program then attempts a load from the locked PMP region at `0x40`.
  It must fetch the exception vector without issuing the denied bus request.
- A separate directed trace restores `jal x0,-40` at `0xb8`. It injects
  no ECC error. The [source monitor](core_driver.svh) checks that the
  internal alert comes from the [PC increment check](https://github.com/lowRISC/ibex/blob/35c95d7a1324bcb6cd0a89c4276949301e8b4823/rtl/ibex_if_stage.sv#L722-L752)
  on that instruction. The [trace checker](core_ecc.py) requires exactly
  20 alert cycles with current PC `0xb8` and next PC `0x90` in the crash
  dump. Missing or extra alerts fail the test. In a separate source
  control run, disabling only branch prediction removed the alert.

The pinned RTL is unchanged. An upstream fix should move the direct
jump into the clean regression after confirming the alert is gone.

## R57 secure pipeline with a branch-target ALU

Run the two pipeline configurations together to compare their behavior.

```sh
python3 -B benchmarks/r31/run.py --core-config secure-target --core-config secure-pipeline
```

The [R57 configuration](core_config.py) sets `BranchPredictor=0` and
`BranchTargetALU=1`. It retains SecureIbex, all three ECC interfaces,
PMP, dummy insertion and writeback. R56 still reproduces the upstream
alert with prediction enabled. The pinned source is unchanged.

The [driver](core_driver.svh) uses the original `jal x0,-40` at `0xb8`
on the clean and register-fault runs. It checks the instruction and
the target `0x90` on all 11 redirects in each run. No PC alert is
permitted. On seeds 45 and 1, data-independent timing remains enabled.
The countdown branch must issue seven targets at PC minus four and one
at PC plus four on exit. Both pipeline configurations check capture and
hold of the writeback dummy marker.

The four exports replay all 508 output bits over nine 768-cycle traces.
Three clean traces require quiet alerts. Six single-fault traces cover
a register read, both cache banks, an instruction fetch, a load and a
store acknowledgement. Cache recovery, trap CSR values and the denied
PMP load are checked as in R55 and R56. This qualification covers the
pinned core and external storage models. It does not establish full-chip
security, timing closure or production readiness.

## R58 ibex_top with clock gate and RAM models

R58 established the top-level comparison with a manually separated clock
gate and cache RAMs. R59 supersedes that partition and keeps the same
external interface, reset contract and simulation checks.

## R59 inferred clock gate

R59 restored the inferred clock gate in every export. It retained a
manual RAM partition for the cache-enabled row until R60.

## R60 direct cache synthesis

Run both top-level rows separately from the core matrix.

```sh
python3 -B benchmarks/r31/run.py --top-config default --top-config icache --top-out build/r63
```

The optional output directory gets a new subdirectory per row. Existing
row directories are never overwritten. Each contains the mapped export,
extended library, cell models and file list. The file list includes the external
storage models. Compile either saved assembly from the Cargo workspace.

```sh
(cd build/r63/default && iverilog -g2012 -DSYNTHESIS -s ibex_top -f mapped.f -o top.vvp)
(cd build/r63/icache && iverilog -g2012 -DSYNTHESIS -s ibex_top -f mapped.f -o top.vvp)
```

### Proof boundary

Each row reads the unmodified upstream top including
`prim_clock_gating`. Slang import drops the unreferenced, side-effect-free
initializer of `unused_scramble_inputs`. Both rows infer a low-transparent
latch on `clk_i`. Its D includes the test override. The word, bit and AIG exports restore
the latch and AND of its Q with `clk_i` in the top module. The mapped
export instantiates a single integrated gate.

The R40 startup reset contract applies to both rows. The partition includes
the original core, integrated flip-flop register file and enable logic.
The gate adds a D output and independent Q and gated clock inputs.
Each SRAM adds five output ports and an independent read-data input.
Require UNSAT for bitblast, AIG construction, cover and mapping
plus independent `equiv` rechecks of the active AIG and mapped logic.
Logic counts and logic proofs exclude the restored latch, gate and RAMs.
R61 checks the RAMs separately. R62 checks the latch and clock gate.

| Row | Override | Logic ports | Word DFFs | Register bits | Unreset bits | Live ANDs | Mapped instances | Area |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| default | None | 73 | 122 | 2,158 | 336 | 42,182 | 41,714 | 51,865 |
| icache | ICache=1 | 97 | 188 | 2,543 | 639 | 47,098 | 47,043 | 59,017.5 |

With `ICache=1`, the source selects four upstream `prim_ram_1p`
instances. Their empty initialization filenames disable the loader.
The [shared lowerer](../../crates/rtl-lower/src/sram.rs) recognizes the
request, write, address, data and mask on each bank. The exported
`ibex_top` contains two 256 × 22 tag banks and two 256 × 64 data banks.
Their 44,032 storage bits and 172 registered read bits are separate from
the logic counts above. Physical RAM, latch and clock gate binding,
lockstep and scrambling remain outside this benchmark.

The cache uses full-word writes. A [separate 512 × 16 test](../../crates/cli/tests/fixtures/sram_tb.sv)
also exercises one-bit masks, disabled writes, output hold and every
address. Run both frontends with Icarus installed.

```sh
cargo test --release -p synth-rs-cli --features slang --test pipeline sram -- --include-ignored
```

### R61 SRAM equivalence

The runner requires four separate `Step proof Equivalent (UNSAT)` results
on the cache row and none on the default row. The [bank checker](../../crates/rtl-lower/src/sram/proof.rs)
compares an independent conditional-update specification with the
expressions used by the [Verilog exporter](../../crates/cli/src/storage.rs).
It also checks the clock, address, controls and data connections on the
completed word partition.

Each Ibex query has eight symbolic inputs and two observations. The
inputs are request, write, data bit, mask bit, address match, old watched
bit, old bit at another address and old registered output bit. Both
the next watched bit and the next registered output bit must agree.
This covers every row and lane because R60 requires a single common
address and bitwise updates. The bank proof assumes equal arbitrary
prior state. It is independent of simulation's zero initialization and
the core's startup reset contract.

Run the fault, budget and waveform checks from the Cargo workspace.

```sh
cargo test --locked --release -p rtl-lower -p synth-rs-cli --all-features sram -- --include-ignored
```

### R62 latch and clock gate equivalence

Both rows require one low-transparent scalar latch on `clk_i` and one
integrated gate. The [SAT query](../../crates/rtl-lower/src/latch/proof.rs)
uses five independent inputs, covering prior Q and the clock and D at two
settled samples. D includes the test override in Ibex. The six observations
are Q at both samples, both gated levels and the rising and falling events.
Each row returns UNSAT. The lowerer also checks clock and data wiring and
traces the original gated event signal to each consuming register.

The [contract](../../../docs/synth-rs/IR_SPEC.md#r62-settled-latch-and-clock-gate-equivalence)
assumes matching prior Q. It checks digital behavior between settled
observations. The assembled simulations still exercise the real RTL event
schedule. Neither check establishes physical clock timing.

Run the latch proof, fault, budget and waveform checks from the Cargo
workspace with Icarus installed.

```sh
cargo test --locked --release -p rtl-lower -p synth-rs-cli --all-features latch -- --include-ignored
```

### R63 storage mapping

Both top runs use `techmap 2 -storage storage.cells`. The
[contracts](../../examples/techlib/storage.cells) specify pin roles and
illustrative area and timing values. The [models](../../examples/techlib/storage.v)
provide functional simulation. The gate exposes both held enable and
gated clock. No separate latch is charged for it.

| Configuration | Storage instances | Storage area | Combined area |
| --- | --- | ---: | ---: |
| default | 1 ICGQ | 5 | 51,870 |
| icache | 1 ICGQ, 2 SRAM256X22, 2 SRAM256X64 | 5,805 | 64,822.5 |

The [binding rules](../../../docs/synth-rs/IR_SPEC.md#r63-storage-cell-binding)
make the external cell behavior a trusted input. These example values
carry no foundry characterization or timing guarantee.

### Assembled simulation

Verilator runs the unmodified top with its actual register file. The
[driver](core_driver.svh) checks both read ports against observed writes.
The directed program executes WFI and checks clock stop, the test-enable
override, timer wakeup and debug entry. The driver allows 256 additional
cycles before the timer so startup cache invalidation can finish. Seeds
45 and 1 check program writes and bus transfers. The cache row also
checks two-way invalidation and repeated hits on the countdown loop.

Icarus replays the recorded external inputs on the word, bit, AIG and
mapped assemblies. All 70 external ports are bound by name. Each of
the 24 replays compares all 464 output bits for 768 cycles. The R44
zero initialization policy also applies to the RAM models at time zero.
The saved assemblies require a testbench to supply reset and initial
conditions for simulation.

## Expected failures without a startup contract

| Top | First reported location | Reduced fixture |
| --- | --- | --- |
| ibex_core (default) | ibex_id_stage.sv:907 | [Replicated instruction registers](replicated_decode.sv) |
| ibex_alu | ibex_alu.sv:91 | [Overlapping arms](unique_overlap.sv) |

The [runner](run.py) requires the pinned location and diagnostic for each
upstream failure and the corresponding diagnostic on the small fixture.
Both checks include the enclosing procedural guards. They allow arbitrary
register states. A witness under these assumptions need not be reachable
during execution.
A new error or unexpected success fails CI. When a limitation is fixed, rerun the original design and promote the
case to a positive test or document and reduce the next blocker.

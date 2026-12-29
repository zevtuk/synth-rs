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
the inactive controller guard. The slang frontend supports blocking
`-=` on named integral variables. Full-core synthesis now stops at an
`inside` expression in the fetch stage.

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

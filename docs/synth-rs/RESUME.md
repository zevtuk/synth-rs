# Start here after clearing the chat

**2026-12-26 · M14 complete.** Run Git at the root and Cargo in
`synth-rs/`. [M14](M14.md) measures the changes on M13 commit
`6d5ccba`. The [native report](m14/native.json) covers 14/17 verified
mappings. All 12 M13 mappings retain their hashes. The new arbiter
and uart_tx mappings require rst high on the first rising edge of clk.
Use `synth -top NAME -assume-reset rst high` for these targets. The
[proof](M14.md#m146--native-induction-and-publication) covers arbitrary
power-up state and all outputs. Ordinary synthesis rejects initialized
state. The independent Yosys comparisons for the two new mappings
are bounded to frames 2–12 after reset in frame 1.

axis_register fails full-output equivalence after reset. axis_srl_fifo
still needs initial array support and picorv32 requires preprocessing.
No M15 scope has been chosen.

Run `python3 -B benchmarks/audit_m14.py` offline or
`python3 -B benchmarks/m14.py` for fresh evidence. The
[handoff](M14.md#m1410--regression-and-handoff) covers 313 Rust tests,
51 Python tests and 96 matching regression trials.

## M13 handoff baseline

Run Git at the root and Cargo in
`synth-rs/`. The [M13 handoff](M13.md) measures working-tree changes
on M12 commit `0c68e7d`. Twelve of 17 original tops map, including
cc_onehot, priority_encoder and cc_popcount. All nine M12 mappings
retain their hashes. Five blockers remain in initial state and preprocessing.
M14 targets 14 verified mappings.

Run `python3 -B benchmarks/audit_m13.py` offline. Fresh native checks
use `python3 -B benchmarks/m13.py` with Icarus, Yosys including Slang,
and yosys-abc on PATH. All 302 Rust tests, 39 Python tests and M10–13
audits passed. The 96 M11 regression trials matched.

## M12 handoff baseline

The M12 measurements use the M11
base `37ae713` plus the compiler changes in this milestone.

[M12](M12.md) freezes 17 unmodified external tops from five upstream
projects. The [manifest](../../synth-rs/benchmarks/external/manifest.json)
pins the revisions, file lists and hashes. All 17 passed [reference
elaboration](m12/reference.json) with four sensitivity diagnostics
on sqrt_int. Run `python3 -B benchmarks/corpus.py --reference` to
materialize the exact files offline and repeat the Icarus checks.
All 35 Python tests and the M10, M11 and M12 audits passed.

[M12.3](m12/native.json) measured 3/17 native mappings with all
33 stage proofs and exhaustive binary simulation. Only cc_stream_filter
counts toward the six-design goal. Two one-bit Gray converters are
smoke tests. Thirteen cases stopped in the lexer and the arbiter
stopped on the second file read. [M12.4](m12/gaps.json) isolated
12 constructs and ran 26 diagnostic variants. Five edited designs
reached word validation. These are separate from native results.

[M12.5–6](M12.md#m125--directives-and-multiple-files) implemented
ordered source loading, file directives, `wire logic` and replication.
The [M12.6 matrix](m12/m126.json) had six mappings. The bitmap
multiplier exhausted the learned-literal budget at bitblast.

[M12.7](m12/m127.json) added edge-triggered `always`, reset-first
event lists and constant `$clog2`. [M12.8](m12/m128.json) enabled
simulation-guided SAT decisions for multiplication and recovered
bitmap_addr with the original query and limits. Nine native designs
map with 99 successful stage proofs. All 16 M11 mapped digests match.
The [eight remaining blockers](m12/m128-gaps.json) are language gaps.

[M12.9](m12/m129.json) passed all nine independent RTL and mapped
simulations plus three combinational and six bounded sequential
Yosys checks. Seven designs qualify after excluding the smoke tests.
See the [formal assumptions](M12.md#independent-formal-boundary).
[M12.10](M12.md#m1210--regression-and-handoff) archived 96 M11
regression trials. Run `python3 -B benchmarks/audit_m12.py` offline.
Fresh compatibility runs also require Yosys on PATH.

M13 retains the 17 original tops, educational library and proof budgets.

## M11 handoff baseline

[M11](M11.md) isolates the first tag comparison proof. The
[CLI replay](m11/baseline.json) matched M10 on all four searches.
Widths 16 and 64 were unknown at M11.1. All original clauses
have at most three literals. The long clauses are learned. In a
[test-only experiment](m11/controls.txt), enabling the existing
simulation probes on the unchanged full formulas proved both widths
in 239 and 851 conflicts respectively. No search policy, IR or
budget changes were made.

M11.3–4 compared [40 deterministic searches](m11/search.csv).
At 16 bits, 99,925 of 100,001 structural conflicts occurred after
the probes ran out. With simulation hints, no fallback decisions
were needed and all learned clauses had at most three literals.
Keeping just the first optional split per plan matched every recorded
counter of the full policy across all four widths. All 14 policies
detected a deliberate double-hit fault at width 8.

M11.5–6 added a watched-pair cache for long learned clauses and
boxed storage in production. The [36 searches](m11/learning.csv)
show matching counters with caching on and off. Propagation time fell
from 27.69 to 4.21 seconds at width 16 and 5.79 to 1.12 at width 64
in one release comparison. First-UIP minimization stays test-only.
It still exhausted conflicts at width 16 and exhausted decisions at 64.

M11.7–8 resolved both tags in production. The structural probe
generator tracks polarity for word designs containing equality or
inequality. The single full query used 225 conflicts at width 16
and 849 at width 64. All four widths passed eleven stage proofs
and RTL, bit and mapped simulation. See [results](m11/resolved.json)
and [raw evidence](m11/resolved.tar.gz).

M11.9–10 completed the [16-case handoff](M11.md#m1110--handoff).
All 96 ordinary and profiled trials passed. The 14 prior mappings
are byte-identical. The [comparison](m11/comparison.csv) separates
the two new results from historical timing and RSS. The final
paired stream_stage_512 median was 0.6% above M10 after restricting
watch cache lookups to learned clauses. The [archive](m11/regression.tar.gz)
contains both comparisons and full suite evidence.

## M10 handoff baseline

[M10](M10.md) starts Phase 2 with an initial workload suite and a
measurement contract. Nine cases passed three synthesis trials each,
plus separate RTL and mapped simulations. See the [baseline JSON](m10/baseline.json)
and [logs](m10/evidence.tar.gz).

M10.3–4 added opt-in CLI command and SAT timings. The [profile](m10/profile.json)
and [control](m10/control.json) matched all baseline mappings, proof
reports and verification results. Seven Python tests passed. The
[trace archive](m10/profile.tar.gz) records 4,302 searches. Solver time
accounted for 66.7% of command time on arbiter_256 and 83.7% on
stream_stage_512. Search policy, budgets and IR are unchanged.

M10.5–6 measured sweep phases and restricted each local comparison to
the union of both cones' input dependencies. The [measurements](M10.md#m105--sweep-cost-breakdown)
show 26.8% and 26.6% lower sweep medians on arbiter_128 and arbiter_256.
The [new profile](m10/sweep-after.json) and [ordinary run](m10/sweep-control.json)
matched all nine baseline mapped hashes and stage proofs. Local sweep
decision counts changed on the four arbiters. Eight Python tests passed.

M10.7–8 added [propagation measurements](M10.md#m107--sat-propagation-profile)
and specialized binary and ternary watch handling. The [new profile](m10/propagation-after.json)
matched all 4,302 queries in the before run on work counters and verdicts.
The ordinary stream_stage_512 median fell 5.7% in the suite and 5.1%
in six alternating pairs. Nine Python tests passed.

M10.9–10 closed the [M10 handoff](M10.md#m1010--handoff). Five
[additional cases](m10/qualification.json) mapped identically across
three builds. Both changes together reduced the 128-register bank
median by 9.1%. The tag comparison at 16 and 64 bits was unknown
on all M10 builds. The initial bitblast proof hit the conflict and learned
literal budgets respectively. M10 emitted neither mapping.
Eleven Python tests and the offline audit of eleven reports passed.

## M9 handoff baseline

The [M9 review and evidence index](M9.md) closes the original curriculum.
Yosys proved the exported `and_gate` truth function and the `timing`
one-step relation for arbitrary matched Q. ABC also checked the translated
AND gate. Both fault injections were detected. The [production gap register](m9/production-gaps.md)
explains why these results cannot authorize a tape-out. Phase 2 retains those limits.

Use [reproduction instructions](M9.md#reproduction-and-regression-review)
to inspect or regenerate the frozen examples. Do not substitute a new run
for the archived one without recording its provenance and verdicts.

## M8 timing baseline

[M8 results and reproduction commands](M8.md) cover the seven-cell
timed library, SDC subset, single-clock pre-layout setup analysis,
area and verified remapping. The [CLI guide](../../synth-rs/README.md#pre-layout-setup-timing-and-area)
shows how to run the examples. For `timing_remap` the selected cover
improved worst slack from −0.092 to +0.048 ns and reduced area from
7 to 5.5 library units. No hold analysis or signoff is claimed.

## M7 sequential baseline

[M7 scope and results](M7.md) cover IR 0.2, feedback normalization,
bounded synchronous traces, binary-to-one-hot recoding and synchronous
read-first 1R1W arrays. The FSM passed induction from reset and a
separate 16-edge check. All 20 feedback forms matched in Icarus.
Memory lowering passed SAT checks through 32×32.

## M6 mapping baseline

The [technology library](../../synth-rs/crates/techlib/README.md) now validates
area-only models and reads a strict Liberty subset. Yosys imported all 24
educational cells. Icarus matched their combinational tables and FF behavior.
No production library has been selected. The [CLI](../../synth-rs/README.md#standard-cell-mapping) now maps and emits structural Verilog.

[Mapped validation](../../synth-rs/crates/techlib/src/mapped.rs) derives
area and combinational order from named connections. The
[matcher](../../synth-rs/crates/passes/README.md#cut-matching-m64) indexes
exact cell bindings including permutations and both input and output
polarity. Tests replayed 1,292 bindings across all truth tables through
four inputs with an extra four-input fixture.

[Combinational covering](../../synth-rs/crates/passes/README.md#combinational-covering-m65m66)
builds a validated slice with explicit polarity costs, sharing and ties.
The SAT proof compares its actual library instances against the AIG.
All 42 small area comparisons matched the independent exhaustive oracle.
At k=4 on freshly lifted examples, both searches pruned alternatives.
Areas use educational units and exclude registers.

| Fixture | AIG ANDs | Cells | Area | Observables proved |
|---|---:|---:|---:|---:|
| controls | 7 | 5 | 6 | 23 |
| aig_bench | 74 | 31 | 54.25 | 10 |

[Full mapping](../../synth-rs/crates/passes/README.md#register-mapping-and-mapped-sat-m67m68)
restores grouped ports, maps each DFF by ID and requires a separate
UNSAT result against the pre-map bits. The following totals include
registers. The selected low-active enable on `controls` uses `hold`
directly, removing one inverter from the earlier slice.

| Fixture | AIG stage | Instances | FFs | Area | Observables proved |
|---|---|---:|---:|---:|---:|
| controls | Lift | 11 | 7 | 38.75 | 23 |
| aig_bench | Sweep after balance and rewrite | 44 | 0 | 59 | 10 |

Both searches pruned alternatives. AIG simplification can increase
mapped area. The educational library lacks some register types required
by `bank`, which is a tested `E_MAP` case. The proof uses actual library
functions and FF controls. It ends at the mapped IR.

All bit, AIG and mapped transformations require UNSAT. The CLI `equiv`
compares the original bitblast directly with the active design unless a
sequential transform established a new state boundary. In that case it
rechecks the relation and compares the retained boundary to the active design.
The [word reference](../../synth-rs/crates/passes/src/equiv/word.rs)
checks lowering independently. The [AIG session](../../synth-rs/crates/cli/src/aig.rs)
retains the bit layout for port grouping and clock identity.

Read [design decisions](DESIGN_DECISIONS.md), [M3 acceptance criteria](M3_REMAINING.md),
the milestone in [the curriculum](CURRICULUM.md) and [IR contracts](IR_SPEC.md)
§§2, 5–8 and 9.4–11. Review the working tree and rerun the checks below.

## Confirm you have the right files

On this host the repository is `/home/ckuo/projects/synth-rs`. From its root
run the following checks.

```sh
git status --short --branch --untracked-files=all
git log -5 --oneline
git remote -v
ls synth-rs/crates/ir/src/{bit,aig}*.rs synth-rs/crates/ir/tests/aig.rs
ls synth-rs/crates/passes/src/{bitblast/mod,const_prop,dce,hashing,stats}.rs
ls synth-rs/crates/passes/src/aig/*.rs synth-rs/crates/passes/tests/{aig,balance,rewrite_sweep,benchmarks}.rs
ls synth-rs/crates/{cli,emit}/src/{aig,mapped}.rs synth-rs/examples/*aig*.sv
ls synth-rs/crates/{techlib/src,passes/src/techmap}/*.rs synth-rs/examples/techlib/*
ls synth-rs/crates/passes/src/equiv/{,sat/}*.rs
ls synth-rs/crates/passes/tests/{bitblast,cnf,equiv,optimize,support/mod}.rs
```

| What | State observed at handoff |
|---|---|
| Repository | [zevtuk/synth-rs](https://github.com/zevtuk/synth-rs), SSH remote `git@github.com:zevtuk/synth-rs.git` |
| `5611ed3` | M0 scaffold, curriculum and IR specification |
| `b3d857a` | M1 frontend and regressions |
| `117033c` | M2 word-level elaboration, validation and simulation Verilog |
| `e6d2cac` | M3.1–M3.8 bit IR, lowering, constant propagation, DCE and tests |
| `e740f6c` | M3.9–M3.10 structural hashing, bit commands and simulation regressions |
| `ae46a49` | M4 miter, CNF, CDCL, replay and mandatory pass verification |
| `78ea650` | M5 SAT-verified AIG optimization and simulation |
| `6ab948d` | M6 SAT-verified standard-cell mapping and structural Verilog |
| `06cdcd6` | M7 register normalization, one-hot recoding and synchronous arrays |
| `255e98e` | M8 timed Liberty, SDC, setup and SAT-verified remapping |
| `58838b4` | M9 external logic checks, handoff packages and production gaps |

### Optional local recovery copy

The original checkout also has an ignored pre-commit source archive at
`synth-rs/build/resume-m3.8-117033c.tar.gz` and an adjacent checksum file.
It was restored and tested separately. It predates the Git status updates
in this guide. The archive covers only M3.1–M3.8.

## What actually runs

The CLI reads one RTL source and elaborates one top. Each transformation is
explicit. `write_verilog` emits structural Verilog when mapped and simulation
Verilog at the word, bit and AIG stages.
Repeating `aig` restarts from the retained bits and `bitblast` restarts
from the retained words. `cuts [k]` analyzes without modifying the graph.

```text
SystemVerilog → AST → WordNetlist
                          ↓ bitblast
                      BitNetlist → const_prop → dce → hashing
                          ↓ aig (from the active bit result)
                         AIG → balance → rewrite → sweep
                          ↓ techmap (after read_liberty)
                    MappedNetlist → structural Verilog
                          ↓ read_sdc (timed library)
                     report_timing → optimize_timing → fresh SAT and STA
```

The educational target is a SystemVerilog-to-ASIC standard-cell synthesizer
in Rust. Explain the hardware model, why choices were made, how to verify
them and where research changes the tradeoffs. The user wants to guide AI
implementation and learn from it. The working pattern has been a milestone
brief, two numbered steps at a time, measured evidence, then a separate
request to commit the completed milestone and brief the next. A local
commit and a remote push are separate actions.

## Build and verify

Use a recent stable Rust toolchain with rustfmt and Clippy, Bash, Icarus
Verilog and vvp. The verified host had Rust/Cargo 1.101.0 and Icarus/vvp
14.0 development builds. These are observed versions, not minimums. Build
from the lockfile. The first run may need access to the Cargo registry.

In a normal Rust environment use the existing PATH. On this machine Cargo
was missing from the default shell PATH. The following Bash setup selects
the persistent local compiler if necessary and the OSS CAD suite if present.

```bash
local_rust="$HOME/projects/lab-asic-design/.tools/rust/rustup/toolchains/stable-x86_64-unknown-linux-gnu/bin"
if ! command -v cargo >/dev/null && [[ -x "$local_rust/cargo" ]]; then
  export CARGO_HOME="$HOME/projects/lab-asic-design/.tools/rust/cargo"
  export RUSTUP_HOME="$HOME/projects/lab-asic-design/.tools/rust/rustup"
  export PATH="$local_rust:$PATH"
fi
if [[ -d "$HOME/opt/oss-cad-suite/bin" ]]; then
  export PATH="$HOME/opt/oss-cad-suite/bin:$PATH"
fi
rustc -V
cargo -V
iverilog -V
vvp -V
```

The local stable toolchain now includes rustfmt and Clippy. To restore
them as needed, use `rustup component add rustfmt clippy --toolchain stable`.

Start at the Git root once, then stay in the Cargo workspace for this block.

```bash
cd synth-rs
cargo build --workspace --locked
mkdir -p build
target/debug/synth-rs -p "read_verilog examples/and_gate.sv; synth; stat; write_verilog build/and_gate.v"
target/debug/synth-rs -p "read_verilog crates/elaborate/tests/fixtures/bank.sv; synth -top bank; stat; write_verilog build/bank.v"
target/debug/synth-rs -p "read_verilog examples/datapath.sv; synth; bitblast; const_prop; dce; hashing; stat; equiv; write_verilog build/datapath-opt.v"
cargo build --release --locked -p synth-rs-cli
target/release/synth-rs -p "read_verilog examples/aig_bench.sv; synth; bitblast; const_prop; dce; hashing; aig; balance; cuts; rewrite; sweep; stat; equiv; write_verilog build/aig.v"
target/release/synth-rs -p "read_liberty examples/techlib/educational.lib; read_verilog examples/controls.sv; synth; bitblast; const_prop; dce; hashing; aig; balance; rewrite; sweep; techmap; stat; equiv; write_verilog build/controls.v"
iverilog -g2012 -gstrict-expr-width -s tb_controls -o build/controls.vvp build/controls.v examples/techlib/educational.v examples/tb_controls.sv
vvp -N build/controls.vvp
cargo test --release --locked -p passes --test benchmarks -- --nocapture
cargo test --locked -p ir --test aig
cargo test --locked -p ir -- --include-ignored --nocapture
cargo test --locked -p passes --lib equiv::sat -- --nocapture
cargo test --locked -p passes --test cnf --test equiv -- --nocapture
cargo test --release --locked -p passes --test balance --test rewrite_sweep --test aig -- --nocapture
cargo test --release --locked -p passes -- --include-ignored --nocapture
cargo test --locked -p techlib -- --include-ignored
cargo test --locked -p passes --test techmap
cargo test --release --locked -p passes --test cover -- --nocapture
cargo test --locked -p passes --lib techmap
cargo test --release --locked -p passes --test mapped -- --nocapture
cargo test --release --workspace --locked -- --include-ignored --nocapture
crates/sv-frontend/tests/regress.sh
scripts/diff_test.sh
scripts/sequential_test.sh
scripts/timing_test.sh
scripts/m9_handoff.sh
cargo fmt --all -- --check
cargo clippy --locked --workspace --all-targets -- -D warnings
git diff --check
```

The simulator-backed tests are ignored by plain `cargo test`. Use
`--include-ignored` as above. The frontend script checks Icarus syntax
acceptance and exact negative diagnostics. The CLI script runs each
self-checking bench on RTL, word, two bit and four AIG forms, requires
PASS and compares logs. The default suite also simulates mapped Verilog
with educational cell models on six fixtures. The optional source, bench
and top arguments select a custom eight-form run.
`SYNTH_RS` overrides the binary. Generated artifacts belong under the
workspace's ignored `build/` and `target/` directories. The curated
[M9 evidence](m9/) preserves the two reviewed snapshots separately.
The standalone M9 script also needs Yosys, yosys-abc and GNU archive
and checksum utilities. Its checks are outside Cargo's test total.

Run the Phase 2 benchmarks separately after other CPU-intensive checks.
The [M10 notes](M10.md) list dependencies and measurement assumptions.

```sh
python3 -B -m unittest discover -s benchmarks -v
python3 -B benchmarks/audit.py
python3 -B benchmarks/run.py
python3 -B benchmarks/run.py --profile
python3 -B benchmarks/qualify.py
```

To audit the full M11 handoff, run `python3 -B benchmarks/audit_m11.py`.
To repeat it, run `python3 -B benchmarks/run.py --extended` and then
`python3 -B benchmarks/run.py --extended --profile`.

For the [current tag proofs](M11.md#m118--production-tag-proofs), run
`python3 -B benchmarks/tag_proof.py` and
`cargo test --release --locked -p passes --lib tag_tests -- --nocapture --test-threads=1`.
Run `python3 -B benchmarks/tag_search.py` for the M11.3–4 release
study including the expensive structural baselines. The Python suite
had 29 tests at M11. See [M11.5](M11.md#m115--long-clause-propagation)
for the learning comparison and counter replay.

## Verification baseline at handoff

The build, listed formatting and Clippy checks, shell regressions and
`git diff --check` passed. The full release workspace run including
simulator tests summed to **285 passed, 0 failed, 0 ignored**. Selected output follows.

```text
PASS: 6 files accepted by both parsers, 14 expected frontend failures
PASS: diff_test
PASS: 20 feedback forms
PASS: sequential_test
PASS: timing_test
575 parameter values matched Icarus
385 sequential samples matched Icarus
1024 comb vectors matched Icarus
1024 ranges vectors matched Icarus
1024 operators vectors matched Icarus
5456 signed/unsigned vectors checked across 18 operations
10920 comparison vectors across six predicates
17272 shift vectors across three shift operators
```

| Fixture | Word cells / bits | Lowered cells / bits | Rewrites | DCE removals | After DCE cells / bits | Merges | Final cells / bits | Depth before → after |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| Arithmetic datapath | 29 / 322 | 950 / 966 | 394 | 201 | 749 / 765 | 92 | 657 / 673 | 59 → 53 |
| Mixed combinational | 79 / 504 | 964 / 974 | 710 | 748 | 216 / 226 | 40 | 176 / 186 | 75 → 19 |
| Generated register bank | 26 / 219 | 410 / 418 | 242 | 348 | 62 / 70 | 4 | 58 / 66 | 12 → 6 |

The bank keeps all 16 bit DFFs. Constant propagation changes depth here
without changing counts. DCE can remove a previously rewritten cell.
Hashing counts duplicate drivers removed. Neither removal pass changes
depth on these fixtures. Buffers count as one stage. Constants, inputs
and Qs start at zero. These counts do not estimate timing or area.

The Rust bit simulator compares each optimization stage against lowering.
The M4 harness checked four Verilog forms on the AND gate, controls,
1,024 datapath vectors, 1,024 mixed vectors and 385 bank samples. Reset
initializes bank state before observation. Suites overlap. The separate M4.8
proof results below apply only to bit IR.

The M4 tests include an exhaustive 1,024-assignment check of the
lowered versus optimized mixed design. The miter has 1,203 cells, including
32 XORs and 31 ORs in the comparison logic. The bank uses 8 input bits
and 16 arbitrary Q bits. Each of the three M3 optimization steps was
checked on the same 64 sampled assignments. These checks use the Rust
API separately from the CLI and the reset-based Icarus trace.

The encoder checks 88 combinations of input and output values across
all eleven combinational kinds and two repeated-operand cases. Tiny
miters enumerate every assignment including internal variables and check
for exactly one legal extension per source assignment before asserting
the root. The AND versus OR query admits two models. Changing a hidden
register enable from D to Q admits four models including both clock values.

| Disagreement query | Variables | Clauses with root | Simulated assignments |
|---|---:|---:|---:|
| Mixed, lowered vs optimized | 1,213 | 3,410 | 1,024 exhaustive inputs |
| Datapath, lowered vs optimized | 1,718 | 5,338 | 1,024 sampled |
| Bank, before vs after constant propagation | 939 | 1,889 | 64 sampled |
| Bank, before vs after DCE | 591 | 1,028 | 64 sampled |
| Bank, before vs after hashing | 239 | 626 | 64 sampled |

For these larger queries, the test simulator supplies all internal values.
Each model satisfied the circuit clauses and failed the asserted query.
Flipping only the root also failed. These checks do not search for other
models or establish UNSAT.

M4.5–6 watched propagation matched independent full scans for 14,848
decision prefixes on all 4,096 subsets of the 12 distinct-variable binary
clauses over three variables, plus 12,382 prefixes on 1,024 seeded mixed
formulas. Tests replay each reason at the point it forced an assignment.
A 20,000-variable implication chain visited 19,999 watched clauses.
Tiny asserted queries produced exactly the brute-force model sets in
a test-only traversal. On the larger fixtures above, decisions on source
bits alone recovered every simulated gate value in the unasserted CNF.
The trail was rolled back to level zero between vectors.

### M4.7–8 evidence

The CDCL tests compare SAT outcomes against exhaustive assignments on
the 5,120 small formulas above. They also check learned clause derivations
by reverse unit propagation. For 256 seeded four-input circuit pairs,
the checker agreed with exhaustive simulation and replayed all 115
counterexamples. The other 141 pairs returned equivalent.

All twelve explicit checks returned UNSAT. Each design was checked
before and after each optimization as well as from bit lowering to the
final hashed design. Counts below are for the end-to-end bit checks.

| Design | Decisions | Conflicts | Learned clauses | Learned literals |
|---|---:|---:|---:|---:|
| Mixed combinational | 1,638 | 563 | 562 | 1,308 |
| Register bank | 368 | 153 | 152 | 263 |
| Datapath | 3,623 | 1,638 | 1,637 | 3,734 |

The bank check includes arbitrary assignments to all 16 shared Qs and
compares D and control functions. Clock and reset metadata are checked
separately. No general sequential equivalence or proof of emitted RTL
is claimed. See the [pass guide](../../synth-rs/crates/passes/README.md)
for default budgets and reproduction commands.

### M4.9–10 evidence

The 50 pass tests are included in the workspace total. Injected faults in
a hidden signal, a D input and an AND gate produced replayed differences.
Malformed output failed validation. With zero decisions on an AND design,
each of the five commands returned `E_LIMIT`. The session retained the
prior netlist and history, and the script stopped before file creation
or replacement.

At M4, `scripts/diff_test.sh` required 25 UNSAT results across five fixtures
and ran the four simulation forms for each. These are the lowering costs
alone. Observables include every word bit plus ports and register sinks.

| Fixture | Sources | Observables | Variables | Clauses | Decisions | Conflicts |
|---|---:|---:|---:|---:|---:|---:|
| and_gate | 2 | 5 | 16 | 39 | 3 | 4 |
| controls | 12 | 49 | 148 | 404 | 127 | 76 |
| datapath | 16 | 370 | 3,096 | 10,067 | 5,197 | 2,382 |
| comb | 10 | 536 | 2,682 | 8,469 | 3,510 | 1,926 |
| bank | 24 | 283 | 1,203 | 3,447 | 587 | 282 |

### M5.1–2 evidence

The 35 IR tests include eight [AIG integration tests](../../synth-rs/crates/ir/tests/aig.rs)
and a builder doctest. All 36 ordered pairs drawn from zero, one and
both phases of two inputs produced just four ANDs. Exhaustive evaluation
matched all four assignments. The register example pruned seven ANDs
to five and preserved the output, D, enable and synchronous reset for
all eight assignments. Reversing fanins yielded the same graph. A
20,000-AND chain exercised iterative traversal. Malformed documents
and invalid builder references were rejected.

The AIG proofs below run through the library and the M5 CLI harness.

### M5.3–4 evidence

All eight [AIG pass tests](../../synth-rs/crates/passes/tests/aig.rs)
passed within the 75 pass tests. Six fixture lifts returned UNSAT at
default limits. Raw means immediately after bitblast. Optimized means
after bit constant propagation, DCE and hashing, before any AIG passes.

| Fixture | Input | ANDs | Literals | AND depth | Decisions | Conflicts |
|---|---|---:|---:|---:|---:|---:|
| bank | Raw | 43 | 150 | 6 | 615 | 160 |
| bank | Optimized | 41 | 146 | 5 | 406 | 159 |
| comb | Raw | 280 | 592 | 23 | 3,051 | 641 |
| comb | Optimized | 272 | 576 | 22 | 1,509 | 480 |
| datapath | Raw | 1,066 | 2,180 | 79 | 15,428 | 9,735 |
| datapath | Optimized | 1,066 | 2,180 | 79 | 6,128 | 1,656 |

Direct simulation checked every primitive on all eight assignments
and the two-register example on all 16 input/state assignments.
Injected faults exercised D, enable, reset, outputs, clock metadata
and a difference visible only when all 32 inputs are high. Budget
exhaustion returned no graph. See the [pass guide](../../synth-rs/crates/passes/README.md#verified-bit-to-aig-lifting-m53m54)
for statistics and boundary semantics.

### M5.5–6 evidence

All eight [balancing and cut tests](../../synth-rs/crates/passes/tests/balance.rs)
passed. The eight-input AND chain kept seven ANDs and fell from seven
levels to three. All 256 input rows matched. A 17-input chain fell from
16 levels to five. The tests cover shared cones, inversion, register
sinks, source identity, output order, mismatch replay and zero decisions.
On two small graphs an independent search over all leaf subsets matched
every minimal cut and every truth-table row for each bound from 1 to 4.

The following balances start from the optimized lifts above. Each
graph-to-graph check returned UNSAT with default limits. Cut counts
refer to the balanced AND nodes, excluding unit cuts.

| Fixture | ANDs | Depth | 2 leaves | 3 leaves | 4 leaves | Decisions | Conflicts |
|---|---:|---:|---:|---:|---:|---:|---:|
| bank | 41 → 41 | 5 → 5 | 45 | 57 | 64 | 343 | 139 |
| comb | 272 → 270 | 22 → 21 | 307 | 570 | 1,148 | 3,092 | 471 |
| datapath | 1,066 → 1,066 | 79 → 79 | 1,303 | 3,153 | 7,302 | 12,035 | 1,780 |

### M5.7–8 evidence

The [fixture pipeline](../../synth-rs/crates/passes/tests/aig.rs)
rewrites each balanced graph above, then sweeps the result. All six
whole-graph checks returned UNSAT. Decision and conflict counts here
refer to these final queries. Earlier M5 tables also reflect the
current AIG probe ordering.

| Fixture | Pass | ANDs | Depth | Local UNSAT | Local SAT | Decisions | Conflicts |
|---|---|---:|---:|---:|---:|---:|---:|
| bank | rewrite | 41 → 39 | 5 → 5 | 1 | 0 | 356 | 138 |
| bank | sweep | 39 → 39 | 5 → 5 | 0 | 0 | 300 | 131 |
| comb | rewrite | 270 → 223 | 21 → 20 | 19 | 0 | 2,400 | 414 |
| comb | sweep | 223 → 203 | 20 → 19 | 12 | 9 | 2,035 | 363 |
| datapath | rewrite | 1,066 → 1,008 | 79 → 79 | 9 | 0 | 18,465 | 9,745 |
| datapath | sweep | 1,008 → 864 | 79 → 76 | 132 | 85 | 17,084 | 9,431 |

Each of 29 rewrites had a cut proof. Of 238 sweep candidates, 144
proved equivalent and 94 had separating assignments replayed on both
cones and the original graph. Rejected pairs stayed distinct. The
[focused tests](../../synth-rs/crates/passes/tests/rewrite_sweep.rs)
also cover shared fanout, four-leaf factoring, phase, constants, DFF
feedback and controls, rare differences, zero decisions and exhaustive
simulation of 24 seeded small graphs. The dictionary searches trees up
to four ANDs. See the [pass guide](../../synth-rs/crates/passes/README.md#cut-rewriting-and-sat-sweeping-m57m58)
for cost and proof semantics.

### M5.9–10 evidence

The [CLI tests](../../synth-rs/crates/cli/tests/pipeline.rs) cover
prerequisites, restarts, deterministic output, proof reporting and
failure before file creation or replacement. The [AIG emitter](../../synth-rs/crates/emit/src/aig.rs)
checks the retained interface and renders ANDs, inversion and DFFs
directly. Tests cover escaped identifiers, repeated loads, constant
inputs, sparse identities and invalid clock or register metadata.

The [standalone harness](../../synth-rs/scripts/diff_test.sh) returned
60 UNSAT reports across six fixtures. Each fixture checks four bit
stages, four AIG stages and two comparisons directly from bitblast.
All 48 Icarus runs matched their respective source logs. The six
fixtures include the five from M4 and [aig_bench](../../synth-rs/examples/aig_bench.sv)
with all 2,048 assignments. The datapath comparison against the swept
graph used 27,567 decisions, 19,618 conflicts and 2,788,414 learned
literals within the default limits. Simulation covers the emitted text.
The SAT boundary ends at the IR.

The [small benchmarks](../../synth-rs/crates/passes/tests/benchmarks.rs)
checked 256 assignments against independent reference functions at every
graph stage and required five UNSAT results per design. Entries are
live ANDs / depth. Counts describe graph structure only.

| Design | Lift | Balance | Rewrite | Sweep |
|---|---:|---:|---:|---:|
| Four-bit adder with carry | 31 / 8 | 31 / 8 | 31 / 8 | 31 / 8 |
| Unsigned comparator | 22 / 9 | 22 / 9 | 15 / 9 | 14 / 9 |
| Four-way mux tree | 9 / 4 | 9 / 4 | 9 / 4 | 9 / 4 |
| Redundant logic | 5 / 3 | 5 / 3 | 3 / 3 | 3 / 3 |
| Eight-input AND chain | 7 / 7 | 7 / 3 | 7 / 3 | 7 / 3 |

### M6.9–10 evidence

The default differential harness logged 88 UNSAT reports and 62 passing
simulations. Six fixtures ran nine forms each. The bank ran eight forms.
For each mapped fixture the CLI lifted the optimized bits and ran balance,
rewrite, sweep and four-leaf mapping. The table includes registers.
Yosys independently read the educational Liberty file and all six emitted
modules. For each top, `hierarchy -check` and `check -assert` found zero
problems, and `stat` agreed on instance count.

| Fixture | Instances | Area | Icarus comparison |
|---|---:|---:|---|
| and_gate | 1 | 1.25 | AND truth table |
| controls | 11 | 38.75 | Clock, enable and reset trace |
| aig_bench | 44 | 59 | 2,048 vectors |
| datapath | 446 | 668 | 1,024 vectors |
| comb | 107 | 177 | 1,024 vectors |
| mapped_ports | 3 | 2.75 | 8 vectors with ties and shared drivers |

An optional structural re-read after the controls command above uses

```sh
yosys -Q -p 'read_liberty -lib examples/techlib/educational.lib; read_verilog build/controls.v; hierarchy -check -top controls; check -assert; stat'
```

The Rust benchmark also maps all four graph stages of each M5 cone,
requiring both cover and full proofs in each case. Entries are instances
/ educational area. The first three rows used pruning.

| Design | Lift | Balance | Rewrite | Sweep |
|---|---:|---:|---:|---:|
| Adder | 14 / 22.5 | 14 / 22.5 | 14 / 22.5 | 14 / 22.5 |
| Comparator | 8 / 14.25 | 8 / 14.25 | 12 / 13.5 | 12 / 13.5 |
| Mux tree | 3 / 6.75 | 3 / 6.75 | 3 / 6.75 | 3 / 6.75 |
| Redundant logic | 3 / 3.5 | 3 / 3.5 | 3 / 3.25 | 3 / 3.25 |
| AND chain | 4 / 5.75 | 5 / 6.75 | 5 / 6.75 | 5 / 6.75 |

## Reading order

1. [Design decisions and implementation map](DESIGN_DECISIONS.md) records the outcomes and rationale through M14.
2. [M3 completion notes](M3_REMAINING.md) retain the original acceptance criteria.
3. [Curriculum](CURRICULUM.md) §§1–5, 7–10 give the learning plan, research topics, milestone briefs, reading list and non-goals.
4. [IR specification](IR_SPEC.md) §§1–8 and 9.4–11 define the contracts. Its M0 status paragraphs are historical.
5. [Workspace usage](../../synth-rs/README.md), [frontend grammar](../../synth-rs/crates/sv-frontend/SUBSET.md), [elaboration](../../synth-rs/crates/elaborate/README.md) and [passes](../../synth-rs/crates/passes/README.md) give the implementation details.

Refresh this checkpoint when milestone status, test counts, commits or
open decisions change. Preserve the distinction between observed results
and future plans.

# Start here after clearing the chat

**2026-12-25 · M4.1–M4.10 complete.** Run Git at the root and Cargo in
`synth-rs/`. Use `git log -1 --oneline --grep="^Complete M4"` to find
the milestone commit.

M5 is next. The proposed first pair covers AIG types and validation,
then canonical AND construction and pruning. See [IR §6](IR_SPEC.md#6-layer-4-aig)
and the [M5 curriculum](CURRICULUM.md#m5---aig-and-boolean-optimization).
Wait for direction before starting M5.

All four bit commands now require UNSAT. The [word reference](../../synth-rs/crates/passes/src/equiv/word.rs)
checks lowering independently. The [checker](../../synth-rs/crates/passes/src/equiv/check.rs)
is callable as `Boundary::new(&before, &after)?.check(limits)?`.
The CLI command `equiv` compares the latest successful lowering with the
active bit result. Keep the simulator suites alongside these checks.

Read [design decisions](DESIGN_DECISIONS.md), [M3 acceptance criteria](M3_REMAINING.md),
the milestone in [the curriculum](CURRICULUM.md) and [IR contracts](IR_SPEC.md)
§§2, 5, 8 and 9.4–6. Review the working tree and rerun the checks below.

## Confirm you have the right files

On this host the repository is `/home/ckuo/projects/synth-rs`. From its root
run the following checks.

```sh
git status --short --branch --untracked-files=all
git log -5 --oneline
git remote -v
ls synth-rs/crates/ir/src/bit*.rs
ls synth-rs/crates/passes/src/{bitblast/mod,const_prop,dce,hashing,stats}.rs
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

### Optional local recovery copy

The original checkout also has an ignored pre-commit source archive at
`synth-rs/build/resume-m3.8-117033c.tar.gz` and an adjacent checksum file.
It was restored and tested separately. It predates the Git status updates
in this guide. The archive covers only M3.1–M3.8.

## What actually runs

The CLI reads one file, elaborates a flat word design and optionally
derives a bit design. Emit either representation as simulation Verilog.
The bit commands are explicit. A fresh `bitblast` restarts from the words.

```text
SystemVerilog → AST → WordNetlist → word simulation Verilog
                          ↓ bitblast
                      BitNetlist → const_prop → dce → hashing
                          ↓            ↓         ↓       ↓
                            bit simulation Verilog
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
cargo test --locked -p passes --lib equiv::sat -- --nocapture
cargo test --locked -p passes --test cnf --test equiv -- --nocapture
cargo test --locked -p passes -- --include-ignored --nocapture
cargo test --workspace --locked -- --include-ignored --nocapture
crates/sv-frontend/tests/regress.sh
scripts/diff_test.sh
cargo fmt -p ir -p passes -p sv-frontend -p elaborate -p emit -p synth-rs-cli -- --check
cargo clippy --locked -p ir -p passes -p sv-frontend -p elaborate -p emit -p synth-rs-cli --all-targets -- -D warnings
git diff --check
```

The simulator-backed tests are ignored by plain `cargo test`. Use
`--include-ignored` as above. The frontend script checks Icarus syntax
acceptance and exact negative diagnostics. The CLI script runs each
self-checking bench on RTL, word, lowered bit and optimized bit Verilog, requires
PASS and compares logs. Its optional arguments are source, bench and top.
`SYNTH_RS` overrides the binary. Generated artifacts belong under the
workspace's ignored `build/` and `target/` directories.

## Verification baseline at handoff

The build, listed formatting and Clippy checks, shell regressions and
`git diff --check` passed. The full workspace run including simulator
tests summed to **156 passed, 0 failed, 0 ignored**. Selected output follows.

```text
PASS: 6 files accepted by both parsers, 14 expected frontend failures
PASS: diff_test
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
The CLI harness checks all four Verilog forms on the AND gate, controls,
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

`scripts/diff_test.sh` required 25 UNSAT results across five fixtures
and ran the four simulation forms for each. These are the lowering costs
alone. Observables include every word bit plus ports and register sinks.

| Fixture | Sources | Observables | Variables | Clauses | Decisions | Conflicts |
|---|---:|---:|---:|---:|---:|---:|
| and_gate | 2 | 5 | 16 | 39 | 3 | 4 |
| controls | 12 | 49 | 148 | 404 | 127 | 76 |
| datapath | 16 | 370 | 3,096 | 10,067 | 5,197 | 2,382 |
| comb | 10 | 536 | 2,682 | 8,469 | 3,510 | 1,926 |
| bank | 24 | 283 | 1,203 | 3,447 | 587 | 282 |

## Reading order

1. [Design decisions and implementation map](DESIGN_DECISIONS.md) records the outcomes and rationale through M4.10.
2. [M3 completion notes](M3_REMAINING.md) retain the original acceptance criteria.
3. [Curriculum](CURRICULUM.md) §§1–5, 7–10 give the learning plan, research topics, milestone briefs, reading list and non-goals.
4. [IR specification](IR_SPEC.md) §§1–5, 8 and 9.4–6 define the contracts. Its M0 status paragraphs are historical.
5. [Workspace usage](../../synth-rs/README.md), [frontend grammar](../../synth-rs/crates/sv-frontend/SUBSET.md), [elaboration](../../synth-rs/crates/elaborate/README.md) and [passes](../../synth-rs/crates/passes/README.md) give the implementation details.

Refresh this checkpoint when milestone status, test counts, commits or
open decisions change. Preserve the distinction between observed results
and future plans.

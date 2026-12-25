# Start here after clearing the chat

**Checkpoint on 2026-12-25 · M3.1–M3.8 committed in `e6d2cac` · next pair M3.9 and M3.10.**

Use the existing **synth-rs** checkout or clone the repository's `main` branch. The repository root contains
`docs/synth-rs/` and the nested Cargo workspace `synth-rs/`. Run Git at the
root and Cargo one directory below it. The original project was split out
of `lab-asic-design`. That older repository is only relevant to the optional
local Rust installation below. No Orca session, chat ID or previous agent
process is needed.

## Prompt for a fresh session

Copy this when ready to **start the next implementation pair**.

> Work in the existing synth-rs checkout. Read docs/synth-rs/RESUME.md,
> DESIGN_DECISIONS.md and M3_REMAINING.md in that directory, then the M3
> section of CURRICULUM.md and IR_SPEC.md §§2, 5 and 8. Inspect Git status
> including untracked files. Preserve the existing M3.1–M3.8 work. Implement
> M3.9 structural hashing and M3.10 CLI, bit simulation emission and
> regressions. Keep the M2 flow working. Exercise both combinational and
> sequential designs, validate each stage and report measured changes,
> commands, results and limitations. Explain the design choices so I can
> direct future work. Leave the changes uncommitted for review.

For discussion only, replace the implementation request with the desired
question. The current handoff itself authorizes no further milestone work.

## Confirm you have the right files

On this host the repository is `/home/ckuo/projects/synth-rs`. From its root
run the following checks.

```sh
git status --short --branch --untracked-files=all
git log -5 --oneline
git remote -v
ls synth-rs/crates/ir/src/bit*.rs
ls synth-rs/crates/passes/src/{bitblast/mod,const_prop,dce,stats}.rs
ls synth-rs/crates/passes/tests/{bitblast,optimize,support/mod}.rs
```

| What | State observed at handoff |
|---|---|
| Repository | [zevtuk/synth-rs](https://github.com/zevtuk/synth-rs), SSH remote `git@github.com:zevtuk/synth-rs.git` |
| `5611ed3` | M0 scaffold, curriculum and IR specification |
| `b3d857a` | M1 frontend and regressions |
| `117033c` | M2 word-level elaboration, validation and simulation Verilog |
| `e6d2cac` | M3.1–M3.8 bit IR, lowering, constant propagation, DCE and tests |

The handoff documentation follows the M3.8 code commit. To check that the
current branch includes the implementation, run
`git merge-base --is-ancestor e6d2cac HEAD` and check for exit status 0.
Preserve any later local work before changing branches.

### Optional local recovery copy

The original checkout also has an ignored pre-commit source archive at
`synth-rs/build/resume-m3.8-117033c.tar.gz` and an adjacent checksum file.
It was restored and tested separately. It predates the Git status updates
in this guide. A fresh clone includes the implementation and current docs
without needing the archive.

## What actually runs

The CLI reads one file, parses and elaborates a flat word netlist,
validates it, prints counts and writes **unmapped word-level simulation
Verilog**. The Rust library also bit-blasts every word cell, propagates
constants and removes dead logic. CLI commands for those bit passes,
structural hashing and emitting the bit netlist remain open.

```text
SystemVerilog → borrowed AST → flat WordNetlist → word simulation Verilog
                                      ↓
                                  BitNetlist → const_prop → dce
                                                             ↓
                                                 next: structural hashing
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

The persistent toolchain supports building and testing but lacked
`cargo-fmt` and `cargo-clippy` when checked. The handoff used a complete
stable toolchain for linting. Its temporary installation may expire.
For a durable install managed by rustup, run
`rustup component add rustfmt clippy --toolchain stable` and select the
matching stable toolchain. Check `cargo fmt --version` and
`cargo clippy --version`. No project code relies on a temporary path.

Start at the Git root once, then stay in the Cargo workspace for this block.

```bash
cd synth-rs
cargo build --workspace --locked
mkdir -p build
target/debug/synth-rs -p "read_verilog examples/and_gate.sv; synth; stat; write_verilog build/and_gate.v"
target/debug/synth-rs -p "read_verilog crates/elaborate/tests/fixtures/bank.sv; synth -top bank; stat; write_verilog build/bank.v"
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
self-checking bench on both original RTL and emitted word Verilog, requires
PASS and compares logs. Its optional arguments are source, bench and top.
`SYNTH_RS` overrides the binary. Generated artifacts belong under the
workspace's ignored `build/` and `target/` directories.

## Verification baseline at handoff

The build, listed formatting and Clippy checks, shell regressions and
`git diff --check` passed. The full workspace run including simulator
tests summed to **119 passed, 0 failed, 0 ignored**. Selected output follows.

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

| Fixture | Word cells / bits | Bit cells / bits at lowering | Cells rewritten by const_prop | Cells removed by dce | Cells left | Primitive depth before → after |
|---|---:|---:|---:|---:|---:|---:|
| Arithmetic datapath | 29 / 322 | 950 / 966 | 394 | 201 | 749 | 59 → 53 |
| Mixed combinational | 79 / 504 | 964 / 974 | 710 | 748 | 216 | 75 → 19 |
| Generated register bank | 26 / 219 | 410 / 418 | 242 | 348 | 62 | 12 → 6 |

The bank keeps all 16 bit DFFs. Rewrites and removals count different
events. DCE can remove a previously rewritten cell. Depth counts buffers
as one stage and treats constants, input bits and register outputs as
sources. These measurements do not estimate physical timing or area.

M2 tests simulate source and word Verilog against a test-only word
interpreter. The bit tests evaluate gates in Rust, compare both optimization
stages to the original bit network, and check the reference values against
RTL in Icarus on 1,024 datapath vectors, 1,024 mixed vectors and 385 bank
samples. The sequential trace resets state before observation. The suites
overlap. No bit Verilog was simulated and no formal proof has run.

## Reading order

1. [Design decisions and implementation map](DESIGN_DECISIONS.md) records the outcomes and rationale through M3.8.
2. [M3 remaining work](M3_REMAINING.md) distinguishes pending choices, proposed interfaces and acceptance tests.
3. [Curriculum](CURRICULUM.md) §§1–5, 7–10 give the learning plan, research topics, milestone briefs, reading list and non-goals.
4. [IR specification](IR_SPEC.md) §§1–5, 8 and 9.4 define the contracts. Its M0 status paragraphs are historical.
5. [Workspace usage](../../synth-rs/README.md), [frontend grammar](../../synth-rs/crates/sv-frontend/SUBSET.md), [elaboration](../../synth-rs/crates/elaborate/README.md) and [passes](../../synth-rs/crates/passes/README.md) give the implementation details.

Refresh this checkpoint when milestone status, test counts, commits or
open decisions change. Preserve the distinction between observed results
and future plans.

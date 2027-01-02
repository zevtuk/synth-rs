# synth-rs

An educational SystemVerilog-to-ASIC synthesis compiler in Rust.

[Next milestones and measurement plan](docs/synth-rs/PLAN.md) ·
[SystemVerilog and ASIC feature register](docs/synth-rs/FEATURES.json)

[M9 handoff and verification evidence](docs/synth-rs/M9.md) includes
two replayable RTL-to-mapped logic checks. The examples use synthetic
cells. [Production and signoff work](docs/synth-rs/m9/production-gaps.md)
remains open.

**[Start here to resume development](docs/synth-rs/RESUME.md)** — checkout
state, setup, test results, recovery and a prompt for a new session.

| If you want to… | Read |
|---|---|
| Review Phase 2 performance and known limits | [M10 measurements and handoff](docs/synth-rs/M10.md#m1010--handoff) |
| Review startup assumptions and 14 verified designs | [M14 evidence](docs/synth-rs/M14.md) |
| Review generated hardware and 12 verified designs | [M13 evidence](docs/synth-rs/M13.md) |
| Review the 17 external RTL designs at M12 | [M12 verification and handoff](docs/synth-rs/M12.md#m129--independent-verification) |
| Audit all 16 regression cases | [M11 handoff](docs/synth-rs/M11.md#m1110--handoff) |
| Reproduce the tag comparison proofs | [M11 SAT analysis](docs/synth-rs/M11.md) |
| Build and run the CLI | [Workspace README](synth-rs/README.md) |
| Understand why the compiler is designed this way | [Decision record](docs/synth-rs/DESIGN_DECISIONS.md) |
| Check milestone status | [Handoff](docs/synth-rs/RESUME.md) |
| Learn the synthesis pipeline and plan future work | [Curriculum](docs/synth-rs/CURRICULUM.md) |
| Check semantics and validation requirements | [IR specification](docs/synth-rs/IR_SPEC.md) |
| Check language support and limitations | [Frontend subset](synth-rs/crates/sv-frontend/SUBSET.md) and [elaboration](synth-rs/crates/elaborate/README.md) |
| Use the Rust synthesis passes | [Passes](synth-rs/crates/passes/README.md) |

Run Cargo commands inside `synth-rs/`. The CLI lowers RTL to bit logic,
optimizes an AIG and maps it to a validated Liberty subset. It requires
SAT equivalence before accepting transformations. Try the
[24-cell educational library](synth-rs/crates/techlib/README.md) with the
[structural Verilog example](synth-rs/README.md#standard-cell-mapping).

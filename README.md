# synth-rs

An educational SystemVerilog-to-ASIC synthesis compiler in Rust.

**[Start here to resume development](docs/synth-rs/RESUME.md)** — checkout
state, setup, test results, recovery and a prompt for a new session.

| If you want to… | Read |
|---|---|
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

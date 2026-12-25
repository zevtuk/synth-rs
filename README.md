# synth-rs

An educational SystemVerilog-to-ASIC synthesis compiler in Rust.

**[Start here to resume development](docs/synth-rs/RESUME.md)** — checkout
state, setup, test results, recovery and a prompt for a new session.

| If you want to… | Read |
|---|---|
| Build and run the CLI | [Workspace README](synth-rs/README.md) |
| Understand why the compiler is designed this way | [Decision record](docs/synth-rs/DESIGN_DECISIONS.md) |
| Continue the current milestone | [M3.9–M3.10 brief](docs/synth-rs/M3_REMAINING.md) |
| Learn the synthesis pipeline and plan future work | [Curriculum](docs/synth-rs/CURRICULUM.md) |
| Check semantics and validation requirements | [IR specification](docs/synth-rs/IR_SPEC.md) |
| Check language support and limitations | [Frontend subset](synth-rs/crates/sv-frontend/SUBSET.md) and [elaboration](synth-rs/crates/elaborate/README.md) |
| Use the bit-level library | [Passes](synth-rs/crates/passes/README.md) |

Run Cargo commands inside `synth-rs/`. The CLI emits word-level simulation
Verilog. Bit lowering and the first two optimizations are library APIs.
Standard-cell mapping and formal equivalence are future milestones.

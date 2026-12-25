# synth-rs (M0 skeleton)

Rust RTL synthesis tool scaffold. **M0 is a skeleton only**: there is no
parser, elaboration, or synthesis pass logic yet.

## Scope at M0

- Workspace with crates: `sv-frontend`, `ir`, `elaborate`, `passes`,
  `techlib`, `emit`, and the `synth-rs` CLI (`synth-rs-cli`).
- `sv-frontend::parse` and `elaborate::elaborate` return clear
  "not implemented at M0" errors.
- CLI command shell supports `-h`/`--help`, `--version`, `-p "<script>"`, and
  the verbs `read_verilog`, `synth` (stub), `stat`, and `write_verilog`
  (byte-exact identity passthrough of the loaded, synthesized source).
- `scripts/diff_test.sh` is a smoke/differential harness. Because
  `write_verilog` is an identity passthrough at M0, it validates harness
  plumbing rather than synthesis; real synthesis begins at M1/M2.

## Layout

```text
synth-rs/
├── Cargo.toml
├── crates/
│   ├── sv-frontend/   # placeholder Span/Token/Ast and parse() stub
│   ├── ir/            # placeholder WordNetlist/BitNetlist/Aig/MappedNetlist
│   ├── elaborate/     # elaborate() stub
│   ├── passes/        # PassStats and placeholder pass types
│   ├── techlib/       # placeholder TechLibrary
│   ├── emit/          # placeholder emit_verilog()/emit_echo()
│   └── cli/           # synth-rs binary
├── examples/
│   ├── and_gate.sv
│   └── tb_and_gate.sv
└── scripts/
    └── diff_test.sh
```

## Build and run

The project-local Rust toolchain lives under `.tools/rust/` at the repository
root. From the repository root:

```sh
export CARGO_HOME="$PWD/.tools/rust/cargo"
export RUSTUP_HOME="$PWD/.tools/rust/rustup"
export PATH="$PWD/.tools/rust/cargo/bin:$PATH"
cd synth-rs
cargo build --workspace
cargo test --workspace
./target/debug/synth-rs --help
./target/debug/synth-rs -p "read_verilog examples/and_gate.sv; synth; stat; write_verilog build/m0_netlist.sv"
```

Run the M0 smoke harness (requires `iverilog` and `vvp`; the script prepends
`$HOME/opt/oss-cad-suite/bin` to `PATH` when present):

```sh
cd synth-rs
scripts/diff_test.sh
# or with a custom example:
scripts/diff_test.sh examples/and_gate.sv
```

Set `SYNTH_RS=/path/to/synth-rs` to use a prebuilt binary. If the default
`target/debug/synth-rs` is missing and `cargo` is available, the script runs
`cargo build`; otherwise it reports the missing binary clearly.

The IR layer contracts are documented in `docs/synth-rs/IR_SPEC.md`.

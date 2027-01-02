# Shared Typed RTL lowering

The library depends on `rtl-ir`, `ir` and `passes`. Frontends and Verilog
emission are development dependencies used by the comparison harness.
The [CLI](../../README.md#selecting-a-frontend) selects shared lowering with
`synth -frontend native` or `synth -frontend slang`.

```rust
use rtl_ir::{IrError, ValidatedDesign};
use rtl_lower::{Hardware, lower, lower_with_reset};
use passes::{equiv::sat::Limits, sequential::ResetProof};

fn ordinary(d: &ValidatedDesign) -> Result<Hardware, IrError> {
    lower(d)
}

fn qualified(d: &ValidatedDesign) -> Result<(Hardware, ResetProof), IrError> {
    lower_with_reset(d, "rst", ir::Polarity::High, Limits::default())
}
```

Call `finish()` on either producer's design before lowering. Keep the
returned proof with qualified hardware and enforce its first-edge reset
assumption. Unqualified initialized designs fail. A failed or inconclusive
proof releases no hardware. Memory wrappers also pass the existing M7
read-first miter before publication. Use `lower_with_limits` to configure
its SAT budget. `Hardware.memory_proof` carries the completed check statistics.

## How the passes work

* [Hierarchy and bindings](src/lib.rs) allocate local declarations before
  wiring ports and drivers. Direct one-bit input bindings propagate clock
  and reset identity. Word validation checks drivers and cycles.
* [Expressions](src/expression.rs) use an iterative traversal. A read cache
  lasts for one evaluation. Static split nets allocate only accessed lanes.
  `Hardware.bits[&signal][&offset]` identifies the word wire and bit for a
  normalized source offset. A signal ID identifies its owning instance.
  For structural arrays multiply the element's distance from the right
  bound by the element width and add the packed offset.
  [R76](../../benchmarks/r76/README.md) routes continuous and child drivers
  of array variables through these lanes. Bounded runtime reads share the
  synchronous memory mux tree and add no state.
* [Processes](src/process.rs) collect all write targets before evaluation.
  [R18](../../benchmarks/r18/README.md) keeps blocking temporaries
  in the current environment, including on clock edges. Register reads
  use pre-edge state. Branch merging propagates missing definitions in combinational
  logic and infers enables for conditional state updates. [R15](../../benchmarks/r15/README.md)
  tracks per-bit coverage for partial combinational writes and merges
  pending field writes over pre-edge state. Reset recognition
  checks the outer guard against both event identities.
  [R19](../../benchmarks/r19/README.md) keeps returned paths separate
  until the enclosing call finishes. Only continuing paths execute the
  remaining statements. Copy-back uses the merged exit values.
* [Explicit latches](src/latch.rs) use the `Hardware.latches` boundary.
  When nonempty, `Hardware.net` alone is an open logic partition.
  Reconnect each D output to its transparent latch and drive its Q input.
  For an integrated gate also drive the generated clock with control AND Q.
  The [CLI exporter](../cli/src/storage.rs) does this at every stage.
  [R62](src/latch/proof.rs) checks two settled samples and both gated
  clock edges, starting with matching arbitrary Q. Each `Latch.proof`
  stores its SAT statistics. Verify physical timing separately.
* [SRAM inference](src/sram.rs) retains large single-port banks in
  `Hardware.srams`. The open logic partition exposes the request, write,
  address, data and mask of each bank. Reconnect registered read data
  using the recorded clock. [R60](../../../docs/synth-rs/IR_SPEC.md#r60-single-port-sram-boundaries)
  specifies the supported form. The [R61 proof](src/sram/proof.rs)
  checks each bank's next state against the export model and verifies
  the final word connections. Each `Sram.proof` stores its own SAT
  statistics. Equality requires matching prior contents and Q.
* [Memory](src/memory.rs) builds the restricted synchronous wrapper from
  entry DFFs and a registered read mux over old Q. `Hardware.rows` maps
  the array ID and logical address to the entry Q wire.

Run the native harness from the Cargo workspace with Icarus and vvp on PATH.

```sh
cargo test --locked -p rtl-lower
cargo build --locked -p rtl-lower --example parity
python3 -B benchmarks/r0/parity.py
```

See the [optional slang build](../slang-sys/README.md) and
[proof scope and fixture matrix](../../../docs/synth-rs/TypedRTL.md).

The [R20–R24 reference tests](tests/profile.rs) check flattened connections,
packed storage with ordered writes, clock events and pattern masks.
[Release checks](../../benchmarks/r26/README.md) compare simulated source,
word, bit and mapped behavior for these fixtures.

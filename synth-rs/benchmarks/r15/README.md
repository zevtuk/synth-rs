# R15 packed data and assignment patterns

[Source](packet.sv) · [Independent vector reference](expanded.sv) ·
[Self-checking bench](tb.sv) · [Rust proofs and rejection tests](../../crates/rtl-lower/tests/packed.rs)

The original adapter stopped at the first enum member in `packet.sv`
with `E_UNSUPPORTED: symbol TransparentMember`. R15 accepts the resolved
enum values and uses slang's packed offsets and member types.

## Packet layout

| Physical bits | Field | Interpretation |
| --- | --- | --- |
| 7–6 | `hdr.state` | IDLE = 00, BUSY = 10, DONE = 11 |
| 5–3 | `hdr.delta` | Signed three-bit value, extended to six bits for `ext` |
| 2–0 | `payload[0:2]` | Index 0 selects bit 2, index 2 selects bit 0 |

The two union members cover the same eight bits. The input cast and
`raw` read must preserve every encoding, including 01 in the state field.
The edited copy inverts delta and replaces payload index 1 with input
bit 7. The named pattern sets the payload from bits 5–3 and zeroes the
header with an explicit enum member and a default. The positional pattern
moves bits 1–0 to the state, 4–2 to delta and 7–5 to the payload.
The separate `[0:1][3:0]` view selects input bit 5 at `[0][1]`.

## Reproduce

From the Cargo workspace, install [slang](../../crates/slang-sys/README.md),
Verilator with C++ build tools, Icarus and vvp.

```sh
export SLANG_PREFIX="$PWD/build/install"
cargo build --locked --release -p synth-rs-cli --features slang
cargo test --locked --release -p rtl-lower --features slang --test packed -- --nocapture
python3 -B benchmarks/r15/run.py
```

Both the comparison to the handwritten vector design and the mapped
equivalence check returned UNSAT. Reversing the three delta bits in the
reference produced a replayed counterexample at input `8'h20`. Output
`edited` differed at bits 3 and 5. All 256 inputs passed source simulation
with Verilator and word, bit and mapped simulation with Icarus.

The Rust tests also compare disjoint alias writes, generated bit offsets
in packed arrays of structs, branch coverage and pending clocked writes.
They reject unequal union widths, duplicate keys, conflicting drivers and
reads or outputs with unassigned bits. The native parser remains limited
to the flat reference. Tagged and soft unions, unpacked aggregates and
runtime indexed writes are outside this milestone.

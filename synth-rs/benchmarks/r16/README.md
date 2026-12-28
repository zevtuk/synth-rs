# R16 fixed arrays and runtime indexing

[Source](arrays.sv) · [Flat mux reference](expanded.sv) ·
[Simulation bench](tb.sv) · [Rust tests](../../crates/rtl-lower/tests/arrays.rs)

Before R16, importing the first two-dimensional wire array stopped at
`arrays.sv:10:16` with `E_UNSUPPORTED: unsupported type`. The optional
slang frontend now accepts this project and lowers the copy, reads and
ordered writes into the shared two-state pipeline.

## Reproduce

From the Cargo workspace with [slang](../../crates/slang-sys/README.md),
Verilator, Icarus and vvp installed, run

```sh
export SLANG_PREFIX="$PWD/build/install"
cargo build --locked --release -p synth-rs-cli --features slang
cargo test --locked --release -p rtl-lower --features slang --test arrays
python3 -B benchmarks/r16/run.py
```

## Layout and priority

The child copies a two-dimensional array through its ports. Each outer
index selects four bits and each inner index selects two. Reading
`out_rows[idx[1]][idx[0]]` gives the following correspondence.

| Outer index | Inner index | Flat bits |
| --- | --- | --- |
| 0 | 1 | 7–6 |
| 0 | 0 | 5–4 |
| 1 | 1 | 3–2 |
| 1 | 0 | 1–0 |

The depth-five table maps source indices 0 through 4 to the corresponding
input bits. The guard leaves the output zero for 5 through 7. The first
write changes one bit of `edited` when the same guard holds. The later
two-bit write wins on overlap. The signed selector ranges from −2 through
1. Its two-bit read reaches both endpoints of each five-bit declaration.

## Evidence

All 8,192 input combinations passed source simulation with Verilator and
word, bit and mapped simulation with Icarus. The SAT comparison against
the flat reference and the mapped equivalence query both returned UNSAT.
The following counts use the educational library and the exact commands
in [run.py](run.py).

| Stage | Cells |
| --- | ---: |
| Word | 169 |
| Bitblast | 7,421 |
| Mapped | 97 |

The first source simulation disagreed at input case 34 with the original
two-bit signed index. At `pos = -2` and `data = 1`, Verilator 5.055
reported zero for `down`. Icarus 14 and the flat reference gave one.
The fixture makes sign extension explicit with a signed 32-bit cast.
Both source simulators then passed. The Rust test separately proves the
original and explicitly extended expressions against the same muxes.

Additional tests cover reversed bounds on array copies, signed elements,
descending part selects, nested runtime writes, nonblocking priority and
M7 memory proof preservation. Negative controls check unsafe endpoints,
wrong guards, signedness changes, mutable indices, variable widths and
oversize arrays.

## Limits

Fixed data arrays and top-level array ports flatten to vectors in
declaration order. The top-level Verilog interface exposes the flat bits.
The importer retains indexed one-dimensional clocked storage for the
existing memory checks. Runtime writes require procedural assignments.
Guard refinement is conservative and limited to comparisons of immutable
inputs with constants. Unsupported cases fail explicitly. See the
[R16 contract](../../../docs/synth-rs/IR_SPEC.md#r16-fixed-arrays-and-runtime-selectors).

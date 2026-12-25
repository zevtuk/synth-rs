# Bit lowering and optimization (M3.3–M3.10)

Call `passes::bitblast(&word)` for a new validated bit netlist and
`BitLowerStats`. The input is immutable. The default budget is 1,000,000
bits including temporaries. Use `BitLowerPass { max_bits }.run(&word)`
to change it. Exceeding the budget returns `E_LIMIT` without a partial result.

Each word signal gets a distinct LSB-first group. Ports retain their
source names and order. Buffers implement wiring between groups. Reductions
use balanced trees, with a final inversion for negative reductions and
logical NOT. Addition uses ripple carry. Subtraction inverts the second
operand and sets carry-in. Negation flips bits above the lowest set bit.
Multiplication adds shifted partial products and discards terms above
the result width. All arithmetic wraps at the word width. Signed extension
must already be explicit in the input.

Equality reduces XOR differences. For ordering, the highest differing bit
decides the result, with reversed priority at a signed operand's sign bit.
Variable shifts use a barrel shifter. Amounts are unsigned regardless of
the amount signal's signedness. Amounts at least as large as the data width
fill the result with zeros or, for arithmetic right shift, the sign bit.

Each word DFF becomes one register per bit. All bits share the original
clock, edge, optional reset signal and polarity, and optional active-high
enable. Reset values are read from the least significant end of the word
literal. The bit netlist preserves feedback through state elements.

The [CLI](../../README.md) exposes each pass and can emit either IR for simulation.

Run from the Cargo workspace with Icarus and vvp available for the ignored tests.

```sh
cargo test --locked -p passes --test bitblast -- --include-ignored --nocapture
```

The tests evaluate primitive gates against integer reference operations.
Icarus runs the original datapath, mixed combinational design and generated
register bank against expected values from a test-only bit simulator.
The register trace initializes all state by reset before comparison and
samples both clock edges and between edges. Formal equivalence starts at M4.

## Optimization passes

```rust
let (bits, lowering) = passes::bitblast(&word)?;
let (folded, propagation) = passes::const_prop(&bits)?;
let (live, removal) = passes::dce(&folded)?;
let (shared, merges) = passes::hashing(&live)?;
```

All three optimizations validate before and after transforming a private copy.
Constant propagation simplifies gates in topological order, bypassing
buffers on combinational inputs and retaining each destination ID.
Register outputs remain unknown even when the register inputs are constant.
DCE walks the validated cell list in reverse from every output and all
register pins. It preserves unused inputs, unobserved registers, and all
surviving IDs and source locations. IDs may have gaps after removal.

Hashing keeps the first combinational driver in validated dependency order.
Its key combines the primitive kind with resolved input IDs. Sorting the
two operands of commutative gates allows `a & b` and `b & a` to share.
Mux operands stay ordered. Each merged driver and its bit disappear.
Consumers, output positions and DFF inputs refer to the surviving bit.
Q bits remain independent. Changes count merges, excluding load edits.
There is no hidden cleanup pass. A different Boolean decomposition can
compute the same value and still have a different key.

Each optimization reports cell, bit and register counts, combinational depth and
the number of cells rewritten or removed. Depth counts buffers as one stage
and constants, primary inputs and register outputs as zero. The statistics
do not estimate mapped area or timing. Proof status remains `NotProven`.

Run `cargo test --locked -p passes -- --include-ignored --nocapture` to
exercise the targeted pass tests and compare all three results
against the original on the vector and trace suites.

# P3 carry-save reduction

The [P2 crossover](CROSSOVER.md) found larger area changes when varying the
graph than when varying the mapper. P3 varies one graph construction choice.
Use the direct frontend on a loop that adds indexed unsigned bits to an
initialized unsigned accumulator. The default remains `balanced`.

```sh
cargo build --release --locked -p synth-rs-cli
python3 -B benchmarks/reductions.py build/reductions
python3 -B benchmarks/test_reductions.py
target/release/synth-rs -p 'read_liberty build/reductions/educational.lib; read_verilog build/reductions/256-csa31/src/cc_popcount.sv; synth -reduction csa31 -top cc_popcount; bitblast; const_prop; dce; hashing; aig; balance; rewrite; sweep; techmap 4; stat'
```

Load the library before mapping with `read_liberty`. The runner uses the
[P1 prerequisites](COMPARE.md) and P2's 14-cell educational library. Pass
`--widths 32` for a smoke run. The explicit reduction option requires the
direct frontend without reset qualification. Other loops keep their existing
lowering. The alternative modes apply only to eligible sums of at least
three bits.

## Implementation and evidence

The [lowerer](../crates/elaborate/src/reduction.rs) consumes triples of equal
weight in FIFO order. For bits a, b, c, set p = a XOR b. The sum is p XOR c
and the carry is (a AND b) OR (p AND c). This preserves the weighted sum.
The sum stays in its column, and the carry advances one column. Once each
column has at most two bits, a single binary add combines the two rows.
Each group fits in the bit length of its input count. All truncations are
modulo the destination width. The original accumulator is added once.

An initial unbounded tree exhausted the fixed-order ABC BDD proof budget
at 128 and 256 bits. Groups of 31 and 63 inputs cap dependencies and use
the full range of five and six count bits. Both passed the original
three-million-node budget. The balanced tree combines partial counts.
No claim is made that these group sizes are optimal.

[Reference results](reductions-reference.json) show area / mapped cell
levels. The native path maps directly before export. ABC maps the same
graph using P2's structural readback check and area recipe. Each pair uses
identical RTL and library bytes. The reference revision is the base checkout
with local changes. The CLI digest identifies the executable.

| Width | Mapper | Balanced | csa31 | csa63 |
|---:|---|---:|---:|---:|
| 32 | Native | 232.75 / 14 | 194.25 / 17 | 194 / 17 |
| 32 | ABC | 229.25 / 15 | 201.5 / 18 | 200.5 / 18 |
| 64 | Native | 498 / 18 | 412.25 / 21 | 409 / 23 |
| 64 | ABC | 488.5 / 19 | 426.5 / 22 | 425.5 / 25 |
| 128 | Native | 1,038.75 / 22 | 850.25 / 25 | 845 / 28 |
| 128 | ABC | 1,022.25 / 23 | 881 / 25 | 878 / 29 |
| 256 | Native | 2,131.25 / 26 | 1,731 / 28 | 1,720.75 / 31 |
| 256 | ABC | 2,086.25 / 27 | 1,794.5 / 29 | 1,786.5 / 32 |

All 24 mapped results passed source-to-mapped equivalence and the Icarus
count oracle. The balanced netlist hashes match the P2 direct control
and path B. [Rust tests](../crates/elaborate/tests/reductions.rs) cover
nonzero seeds, narrow destinations, wraparound and partial groups.

At 256 bits, csa31 saves 400.25 area units for two extra levels. Moving to
csa63 saves a further 10.25 for three more levels. Use csa31 for a modest
depth increase or csa63 for minimum area on this benchmark. Keep balanced
for the shallowest circuit. The library lacks delay characterization and
the comparison covers only one family.

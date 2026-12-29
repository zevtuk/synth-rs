# P11 shared decoding in timed area recovery

The [P11 measurements](predecode-reference.json) repeat the [P10 suite](PARITY.md)
on the same RTL, Nangate cells, timing constraints and proof budgets.
The priority encoder exposes the valid bit, binary index and one-hot
selection. All three outputs participate in simulation and equivalence.

| Width | P10 area | P11 area | ABC area | P10 ns | P11 ns | ABC ns |
|---|---:|---:|---:|---:|---:|---:|
| 8 | 19.684 | 19.684 | 18.354 | 0.355822 | 0.355822 | 0.337263 |
| 32 | 114.912 | 99.750 | 110.656 | 0.631072 | 0.522231 | 0.650029 |
| 64 | 241.262 | 198.436 | 201.096 | 0.832658 | 0.580157 | 0.588933 |

At 64 bits, area fell 17.75% and OpenSTA delay fell 30.32% relative to
P10. The new implementation uses 214 cells versus 206, but the smaller
cells save area. At 32 bits, area fell 13.19% and delay fell 17.25%.
The 8-bit encoder has no profitable shared bank in this search and
remains larger and slower than Yosys/ABC.

## Why the change helps

The 64-bit P10 netlist uses 57 AND4 cells. Many outputs repeat three
literals and vary only the fourth. Two consecutive cells on the worst
path, a NAND4 and its inverter, drove 38.317 and 34.021 fF. Together they
accounted for 0.331 ns of delay. The mapper had sized up two other gates
to accommodate the original loads.

P11 builds one active-low signal for each repeated row. For example,
`R = !(a & b & c)` and `C = !d` give `!(R | C) = a & b & c & d`.
Eight NAND3 rows now serve 63 two-input NOR outputs. The last one-hot
output remains wired directly to the highest-priority input. The
NAND4 delay on the critical path fell from 173 to 84 ps. A trial
after ordinary area recovery reached 201.628 area units and 0.585546 ns
in native timing. Sharing before recovery lets sizing see the reduced
loads and produced the final 198.436 area units.

The [implementation](../crates/passes/src/techmap/timing/predecode.rs)
recognizes AND and NOR truth tables on terminal outputs. It uses existing
complementary nets for row inputs and rematches a column producer only
when every sink participates and the column has no other observers.
Cell names and RTL names play no role. Each recovery pass tries at most
one bank, choosing the largest group by common input support. It requires
a strict area saving, full timing analysis, matching endpoint checks,
no new or worse violations, and satisfaction of area and depth limits.
The actual mapped cover and bit-level design still have to pass their
usual equivalence proofs. The search can miss smaller profitable groups.

## Controls and limits

* At 1 ns, only these two native rows changed among 54 runs. All 16
  native combinational configurations met setup, versus 15 for Yosys/ABC.
  Median paired area tied. The sequential coverage gaps remain.
* A separate 600 ps native replay tests recovery from negative slack.
  P10 rejected the design with −185.399 ps candidate slack. P11 passed
  195 simulation vectors and ABC equivalence. OpenSTA measured 580.157 ps,
  leaving 19.843 ps. The local timing search reached its trial limit
  before recovery. This is a pre-layout estimate with zero wire delay.
* The 40 [carry runs](PHASE.md) reproduced all P8 mapped hashes, areas
  and delays. Unit tests exhaust all 64 input patterns on a mixed-polarity
  fixture and check rejection for shared or observable columns, missing
  cells, high cost, timing violations and area or depth limits.

## Reproduction

Build the pinned P10 CLI at `706a78f` in a separate worktree. Use the
[P9 environment](REAL.md#reproduction-and-interpretation) and fresh
directories. The replay adds two subdirectories and writes
`build/p11real/predecode.json`. Its 600 ps runs are separate from the
1 ns medians. The script checks the archived P10 binary hash.

```sh
cargo build --release --locked -p synth-rs-cli
python3 -B benchmarks/real.py /path/to/Nangate.lib build/p11real --sta /path/to/sta --jobs 4
python3 -B benchmarks/predecode.py /path/to/p10/synth-rs build/p11real --sta /path/to/sta
python3 -B benchmarks/qor.py /path/to/Nangate.lib build/p11carry --sta /path/to/sta --jobs 4 --carry
python3 -B -m unittest discover -s benchmarks
cargo test --release --locked --workspace
cargo test --release --locked --workspace -- --ignored
```

# Timing-driven technology mapping

The area cover keeps the cheapest cell for a given output polarity and
input demand. This loses drive and pin alternatives before timing can
distinguish them. On a NAND with 50 ps input slew and 15 fF load,
the previous k=2,3,4 search chose NAND2_X1 in every case. OpenSTA
measured 70.255 ps. Rematching the same function to NAND2_X4 took
40.072 ps and raised area from 0.798 to 2.394 library units.

The [new pass](../crates/passes/src/techmap/timing.rs) also considers
pin permutations and two-gate replacements. A four-input parity chain
at 5 fF took 171.154 ps in the area cover. With sizing and pin permutations
alone it took 150.720 ps at area 7.714. Allowing a truth-table-checked
exchange of two inputs balanced the chain. Under the original 4.788 area
budget it took 119.490 ps. Without a cap it took 113.174 ps at area 6.65.

## Results

The [report](timing-map-reference.json) contains six small combinational
designs at three output loads each. Ratios are medians of the 18 paired
OpenSTA arrival times and library areas. Each comparison counts the
candidate's faster, tied and slower arrivals in that order.

| Candidate | Reference | Faster / tied / slower | Arrival ratio | Area ratio |
|---|---|---:|---:|---:|
| Timing capped at native area | Native area | 8 / 10 / 0 | 1.000 | 1.000 |
| Maximum slack | Native area | 16 / 2 / 0 | 0.811 | 1.786 |
| Timing capped at native area | Yosys/ABC | 2 / 7 / 9 | 1.023 | 0.889 |
| Maximum slack | Yosys/ABC | 12 / 6 / 0 | 0.949 | 1.385 |

At a 50 ps target, five uncapped results met setup. Three each met
setup for the native area, capped and ABC runs. The uncapped search
can spend substantial area on small gains. For example, at 2 fF XOR
arrival fell by 0.890 ps for a 50% area increase. The capped results
use the native area budget, which can differ from ABC's area. These
small examples do not establish an advantage on large or routed designs.

## Reproduce

Use the [Nangate file](NLDM.md#direct-mixed-library-import) matching the
report hash, absolute paths and a fresh output directory.

```sh
cargo build --release --locked -p synth-rs-cli --features slang
python3 -B benchmarks/timing_map.py "$NANGATE_LIB" build/timing-map --sta "$STA"
cargo test --locked --release -p synth-rs-cli --test timing_map
```

The [runner](timing_map.py) uses NAND, two cascaded NANDs, MUX, XOR,
four-input parity and mixed six-input logic. The three native modes start
from the same optimized AIG and k=4. The comparison flow uses Yosys
`synth -noabc` and `abc -liberty` with a 50 ps target and 2, 5 or 15 fF
load. ABC uses an INV_X1 driver during mapping. Native mapping uses fixed
50 ps input transitions. The front ends and mapping objectives differ.

OpenSTA evaluates all 72 emitted netlists using the same 50 ps input
transition, zero external delay, selected output load, and Nangate
library with its default wire model disabled. Across 54 native results
the maximum absolute difference from OpenSTA was 0.000490 ps. The
runner checks a 0.001 ps tolerance and rejects timing regressions
relative to native area mapping or a breached area cap.

Both native proof stages must succeed. The runner repeats `equiv`
against the bitblast reference, and checks all 128 assignments including
the unused clock on every emitted netlist using Icarus and cell models
generated independently by Yosys. Tool logs remain in the output directory.

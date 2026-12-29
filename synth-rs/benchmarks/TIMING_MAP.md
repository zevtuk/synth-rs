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

## Timing-aware area recovery

Add `-recover-area` to `techmap -sdc` when an endpoint may spend positive
slack to reduce area. The default area objective of `synth_auto -sdc`
uses the same recovery after timing repair. Explicit slack and depth
objectives retain their previous behavior.

Run the [comparison](timing_map.py) with the dependencies described
above, a fresh output directory and the same hash-pinned library.

```sh
python3 -B benchmarks/timing_map.py "$NANGATE_LIB" build/recovery --sta "$STA" --recovery
```

The [recovery report](area-recovery-reference.json) compares three
native mappings of the same optimized AIG. It records area-only mapping,
maximum slack and maximum slack followed by recovery. The 50 ps
experiment repeats the original target. A second 150 ps target allows
the longer parity and mixed logic paths to meet setup and exposes
more opportunities to reduce area. Both use 50 ps input transitions.

| Period | Smaller / unchanged / larger | Sum of areas before | Sum after | Reduction | Setup met before / after |
|---|---:|---:|---:|---:|---:|
| 50 ps | 4 / 14 / 0 | 76.342 | 69.958 | 8.4% | 5 / 5 |
| 150 ps | 16 / 2 / 0 | 76.342 | 46.018 | 39.7% | 18 / 18 |

Each row counts 18 design and load combinations. Percentages use the
sum of library areas over those cases. The baseline is maximum slack.
The area-only flow met 3 and 14 deadlines respectively. OpenSTA found
no new violations and no increase in delay on the 13 failing cases.
All 108 emitted netlists passed exhaustive Icarus simulation and native
equivalence checks. The largest absolute difference between native
and OpenSTA arrival was 0.000490 ps.

For example, the 5 fF NAND cascade took 55.247 ps at area 1.596 in the
area-only flow. The fast mapping brought arrival to 44.754 ps at area
3.724. At a 50 ps deadline, recovery chose two NAND2_X2 cells at area
2.660 and arrival 48.924 ps. This saves 28.6% of the fast mapping's
area while retaining 1.076 ps of setup margin.

The sweep covers small, single-output combinational designs under zero
wire load. [Synthetic regressions](../crates/cli/tests/timing_map.rs)
also check multiple endpoints, a previously violated deadline, area
caps and a gate merge that needs the original cover as a fallback.
The bounded search does not guarantee a minimum-area solution.

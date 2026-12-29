# Native combinational Liberty timing

Run from the Cargo workspace with the Slang-enabled release CLI, the
NangateOpenCellLibrary file identified by SHA-256 in the
[results](nldm-reference.json), an absolute path to OpenSTA and a fresh
output directory.

```sh
cargo build --release --locked -p synth-rs-cli --features slang
python3 -B benchmarks/nldm.py "$NANGATE_LIB" build/nldm --sta "$STA"
```

The [runner](nldm.py) extracts INV_X1 and NAND2_X1 for native import.
It copies the timing template, original timing groups, functions, pin
capacitances and areas. It omits unrelated library attributes, power and
layout groups. This extraction depends on the specific file hash.
The native parser still requires a [subset](../crates/techlib/README.md#liberty-timing-subset).

For an inverter, NAND and two cascaded NANDs, cross input transition
times of 20, 50 and 100 ps with output loads of 2, 5 and 15 fF. The CLI
runs `synth_auto -sdc` and reports worst arrival. OpenSTA 2.0.17 reads
the same emitted Verilog twice, first with the original library and then
with only the default wire load declaration removed. Both runs use the
same physical loads, expressed in pF for native SDC and fF for OpenSTA.

| Comparison against native arrival | Largest absolute difference |
|---|---:|
| Original library with default wire model | 2.592 ps |
| Matched zero-wire model | 0.000495 ps |

The zero-wire check fails above 0.001 ps, one unit in the last printed
digit of the native report. All 27 cases passed. The original library
comparison measures sensitivity to an omitted wire model.

The two-stage case at 20 ps and 15 fF checks directional loading. Using
the common A2 capacitance of 1.664199 fF gave 64.775 ps. The falling
load of 1.502278 fF gives 64.209 ps against OpenSTA's 64.208739 ps.
This sweep checks worst arrival on short combinational paths. It makes
no claim about sequential characterization, routed timing or area gains.

## Direct mixed-library import

The `--full` run passes the **unmodified** hash-pinned file to native
`read_liberty -comb`. It keeps the two OpenSTA runs above. Supply absolute
paths for the library and STA executable, and a new output directory.

```sh
cargo build --locked --release -p synth-rs-cli --features slang
python3 -B benchmarks/nldm.py "$NANGATE_LIB" build/full --sta "$STA" --full
SYNTH_RS_COMB_LIB="$NANGATE_LIB" cargo test --locked --release -p techlib --test simulation -- --include-ignored --nocapture
```

The [direct import report](nldm-comb-reference.json) records each mapped
gate, arrival and exclusion. The importer accepted 90 of 135 cells. The
45 exclusions comprise 16 flip-flops, 10 cells marked `dont_use`, 8 state
tables, 6 tri-state drivers and 5 latches. These categories count each
cell once. The excluded set includes LOGIC0_X1 and LOGIC1_X1, so designs
requiring tie cells need a library with eligible ties.

The original 27 test points retain the same mapped gates and reported
arrivals. The additional 27 cover XOR2_X1, MUX2_X1 and AOI21_X1. Their
conditional arcs exercise both changes of polarity and multiple delays
for the same polarity. Across all 54 points, the largest absolute
difference against OpenSTA with zero wire load was 0.000495 ps.

The simulation command independently reads the same file with Yosys
0.71+207 (1813f7b2b), emits Verilog and uses Icarus to check each
imported output against the native truth table for every input vector.
All 1,302 output rows across 90 cells matched. This is a functional
check of the whole imported set. Timing comparisons cover only the
mapped instances in the report.

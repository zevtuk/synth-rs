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

# R79 · Ibex timing through physical implementation

[Timing and rank tables](table.md) · [Observations](observations.json.gz) · [PDK pins](pdk.json)

## Decision

**Use early warnings for triage. Refresh rankings after clock-tree
synthesis before choosing endpoints to optimize.** On held-out ICache,
the weighted bit predictor found 20 of the 20 worst gated setup endpoints
in the typical pin-load model and **zero** of the routed 20. The same
routed comparison scored 17/20 after CTS and 12/20 after global routing.
Across all four endpoint groups CTS found 56/80 and global routing
59/80. The stage that works best varies by check. The two Ibex variants
do not establish accuracy on unrelated designs.

At typical voltage and temperature with test inputs open, the worst
routed gated endpoint was `__synth_logic._u446362.ff/D`. It ranked
774th at bit level, 883rd with pin loads, fifth after placement and first
after CTS. The largest step on that path ended at inverter
`__synth_logic._u52/Y`. Its 3.49 pF load exceeds the 0.30 pF limit by
more than 11×. Investigate the inverter and its upstream register
`__synth_logic._u52163.ff/Q` together. The latter was also an
[R70 repair target](../r70/README.md). Delay estimates on overloaded
nets have high uncertainty.

## Timing and physical limits

Neither assembly meets the assumed 20 ns period. At the typical open view
the worst setup slack was −59.405 ns on default and −79.618 ns on ICache.
The latter ends at SRAM bank 2 address bit 1. Gated hold and reset recovery
also fail on both. CTS reduced the ICache gate load from 14.839 pF after
placement to 0.020 pF. Its extracted load was 0.023 pF. That improvement
does not address the thousands of remaining slew violations. Tying test
enable low changed the routed cache latch hold slack from 0.246 to
0.863 ns without changing the worst setup endpoints.

OpenROAD reported fully routed signal nets after the same four repair
iterations. Default had zero final router violations and ICache had one
Metal2 spacing violation on `__synth_logic._n5357`. Keep the cache
result for correlation only. OpenROAD skipped some unsupported LEF58
enclosure rules. The SRAMs had pin alignment warnings and CTS reached
the warning limit for missing clock paths during construction. The
independent final OpenSTA checks found the expected gated register
counts (2,154 and 2,539), both clocks and no `check_setup` warnings.
The extracted views had 420 and 404 unannotated drivers respectively,
none partially annotated. None of the listed drivers occurred on the
reported top-20 data or clock paths. This leaves coverage outside those
paths uncertain.

There is no power grid, pad ring, fill, IR drop, crosstalk analysis,
variation derating, independent foundry DRC or LVS. The estimates are
for comparing stages. They cannot establish signoff frequency.

## Experiment

The experiment reuses both [R65](../r65/README.md) flattened SG13G2
assemblies and the [R67](../r67/README.md) rankings without retuning.
Default is the development configuration. ICache is held out, though
the configurations share RTL. The additional clock-tree buffers are
physical modifications to the original assemblies. R70's two preselected
buffer trees are outside this comparison.

- **Cell corners.** Typical at 1.20 V and 25 °C, slow at 1.08 V and
  125 °C. Both include matching 256×32 and 256×64 SRAM tables where
  required. The available 1.32 V fast standard cells use −40 °C and
  SRAMs use −55 °C. We excluded that combination. All reported corners
  reuse the same nominal wire model per stage. No RC min/max pairing.
- **Modes.** Open preserves R65 visibility of test and reset inputs.
  Functional fixes only `test_en_i` low by case analysis. Both use the
  [same SDC](../r65/ibex.sdc), including a propagated 20 ns root and
  combinational generated clock. No false paths, multicycle paths,
  asynchronous groups or reset-release exceptions were added. This is
  a sensitivity check, without a scan protocol or scan timing model.
- **Stages.** Flat uses pin capacitance only. Placed and CTS use placement
  estimates, global uses global-route estimates, and routed uses OpenRCX
  on detailed signal wires. The [floorplan](physical.tcl) fixes a 1,700 µm
  square die, a 20 µm nominal margin, four SRAM locations on ICache,
  0.54 placement density, Metal2–5 signal routing and Metal3–5 clock
  routing. Layer estimates follow the pinned LibreLane configuration.
  Only the two automatic standard-cell wire-load defaults are removed.
- **Identity.** The input SHA-256 values must match R67. The physical
  writer emits implicit `one_` and `zero_` nets in place of Verilog
  constants. Restore their values, read both graphs with Yosys, contract
  non-inverting buffers and ignore unconnected dummy loads. Require
  the same cell types, top ports, constant bits and one-to-one signal
  mapping at original pins. A mismatch stops [collection](collect.py).
  The two ideal rails are marked special for signal routing. This check
  does not verify a physical power network.

## Scoring and coverage

OpenSTA reports one path per endpoint, separated by root/gated capture
and max/min. The [collector](collect.py) checks the first 20 against
JSON paths and retains every ranked endpoint and slack. The R65 reset
recovery/removal and latch checks are separate from top-20 ranking.
Each cache bank must show timed paths for address, data input, memory
enable, write enable, read enable and data output at both max and min.
BIST is disabled and write masks are static in the pinned binding.
These checks establish representative paths, not exhaustive macro arc
or pin coverage.

The [report](report.py) compares frozen weighted word, bit and AIG
orders to each view. It also compares earlier STA orders to detailed
routing in the same corner and mode. For each reference top 20, count
hits at predicted ranks 1–20 and average the absolute distance in rank
among matches. Missing endpoints remain misses. The derived SRAM read
enable is the inverse of WR in the physical binding and has no separate
early identity. Keep OpenSTA's order for near ties, allowing up to 1 ps
of numerical inversion in the text reports. Rank error is sensitive to
ties. No prediction changes the circuit or constrains the proof.

## Reproduction

Offline checks use Python 3.10+ from the Cargo workspace.

```sh
python3 -B benchmarks/r79/test_correlation.py
python3 -B benchmarks/r79/report.py | diff -u benchmarks/r79/table.md -
python3 -B benchmarks/r79/report.py --detail
```

For a new physical run use a fresh output directory. The measured tools
were [OpenROAD 27Q1-36-g7327163d41](https://github.com/The-OpenROAD-Project/OpenROAD/releases/tag/27Q1-36-g7327163d41),
OpenSTA 3.2.0 `057522f041` and Yosys 0.71+207 `1813f7b2b`.
The release Linux tarball SHA-256 was
`0f2ed1cc3fcd5f323477b235e8556e1e8fe83deb7d841e922421b1116236b2a2`.
Generate R65 first. Use `--pdk /path/to/IHP-Open-PDK` on the first
command for a local checkout, otherwise the script downloads and verifies
[the pinned IHP files](https://github.com/IHP-GmbH/IHP-Open-PDK/tree/e73adb4045731ddec21634146d536380057f6a26/ihp-sg13g2).
The physical scripts require substantial runtime. CI rescores the archive.

```sh
python3 -B benchmarks/r79/physical.py build/r65 build/r79-new
python3 -B benchmarks/r79/measure.py build/r79-new --jobs 2
python3 -B benchmarks/r79/collect.py build/r79-new build/r79-new/observations.json.gz
python3 -B benchmarks/r79/report.py --input build/r79-new/observations.json.gz
```

Review the new observations before replacing the archive. Placement,
routing and tool releases can change near-tied rankings. The local run
used two independent OpenROAD processes, four threads per placement and
five per detailed route. Each STA process handled a single view.

# R81 · Load repair on refreshed Ibex assemblies

[Paired results](table.md) · [Machine-readable decisions](decisions.json) · [Measurements](observations.json.gz)

## Decision

**Reject both candidates. Keep the original R80 exports.** All four
routes completed, but the original designs still fail timing and electrical
checks. Neither candidate enters the production synthesis flow.

| Typical open, extracted | Default | ICache |
|---|---:|---:|
| Added buffers | 267 | 272 |
| Worst root or gated setup slack, ns | −72.150 → −36.662 | −85.550 → −45.300 |
| Recovery slack, ns | −17.566 → +17.287 | −72.392 → +17.382 |
| Removal slack, ns | +3.526 → −0.166 | +1.483 → −0.550 |
| Slew violations | 15,542 → 10,463 | 18,391 → 13,743 |
| Capacitance violations | 233 → 229 | 500 → 441 |
| Router violations | 0 → 0 | 4 → 145 |

Default gated hold slack also dropped from −0.836 to −0.843 ns.
On ICache the baseline had four Metal2 spacing reports. The trial
had 48 spacing reports and 97 short reports. These are report entries
and may overlap. The trial timing describes the intended netlist with
extracted parasitics. Its physical connections cannot be certified.
Structural equivalence and zero-delay simulation cannot clear a metal short.

Extracted reset load fell from 15.60 to 0.42 pF on default and from
16.56 to 0.32 pF on ICache. All eight selected data drivers ended below
0.30 pF, but two new ICache buffer outputs exceeded that limit. The
typical open views had 421 and 407 unannotated drivers on the original
designs, and 420 and 405 on the trials. None appeared on the checked
top-20 data or clock paths. Coverage outside those paths remains open.

The reset path illustrates why global routing is useful for screening.
The default input load dropped from 16.57 to 0.48 pF and recovery improved,
but the earliest reset release moved closer to the clock edge. Slow
functional removal was already negative at global routing on both trials.
A future trial should isolate data buffering from reset distribution,
screen minimum reset delay against the propagated clocks, and inspect
congestion near the cache banks before committing to detailed routing.
The combined placement and CTS reruns prevent attributing a timing change
to any single driver.

## Experiment

Use the exact [R80](../r80/README.md) flattened SG13G2 exports. The original
netlists remain unchanged. Compare a separate buffered candidate for each
top. No R79 endpoint names or old placement coordinates enter selection.

1. Regenerate the original placement, CTS, global route, detailed route and
   nominal extraction. After global routing, use OpenSTA's typical open
   capacitance violations to select the four most heavily loaded eligible
   data pins. They are two flip-flop outputs and two inverter outputs on
   each assembly. The asynchronous recovery report supplies the reset
   port load. The trial can start before detailed routing finishes.
2. Read actual bit connectivity with Yosys to resolve aliases. Limit
   changes to scalar combinational data inputs and asynchronous SET_B
   and RESET_B pins. Sort sinks by interleaved physical X and Y coordinate
   bits (Morton order), using the pin name to break ties. Build equal-depth
   trees with the [R70 partitioner](../r70/repair.py), at most 16 loads per
   driver, using only non-inverting sg13g2_buf_4 cells. Each tree has two
   buffer levels here. The trial reruns placement and CTS from scratch.
3. Validate both library corners and re-read the trial. Check every
   inserted buffer pin, parent and leaf. Contract the buffer paths and
   require the same partition of every original port and cell pin,
   preserving constants, cell types and port directions. Check the
   physical exports against their respective flat inputs, including
   clock buffer contraction and output-free CTS dummy loads. Unrecognized
   cell substitutions and incomplete proofs abort collection.
4. Replay [R64](../r64/README.md) against upstream RTL on both candidates.
   Directed and seeded simulations each observe 464 output bits for 768
   cycles. The R80 startup reset, unreset state and memory initialization
   assumptions still apply. The structural check establishes ideal digital
   equivalence. Analog reset release and skew require timing analysis.
5. Compare each routed check in the same corner and mode. Fall back to
   the original if **any** slack decreases, including positive slack,
   any slew or capacitance violation count increases, the router violation
   count rises, the router reports shorts, a selected root fails to shed load or the trial lacks
   required path annotation. Missing evidence aborts the decision.
   Earlier checkpoints are diagnostic. The JSON identifies the selected
   flat SHA-256 and lists every veto, including individual SRAM arcs.

The implementation used OpenROAD 27Q1-36-g7327163d41, OpenSTA 3.2.0
and Yosys 0.71+207. The [PDK inventory](../r79/pdk.json) pins the physical
inputs. The R80 flat hashes are
`edcfc9f463ee82c5b1322544c214fbbdace97732adb978bb63d720df4281cc8f`
for default and
`403a824cb473f665c44a1b22ac4adf5226fa517108d4eba78cc94676191847e7`
for ICache.

The [R79 scenarios](../r79/README.md) use a 20 ns root and generated
clock, typical and slow matching cell/SRAM libraries, open and functional
test-enable modes, and the same nominal RC rules. A routed result can
still have violations. There is no power grid, fast matched SRAM corner,
variation, independent DRC or LVS. Counts reflect the router and OpenSTA
checks only. The reset input is a port with an assumed transition. The
0.30 pF buffer output limit does not apply to that port.

Area sums the typical Liberty area of every leaf, including macros, CTS
buffers and dummy loads after routing. GNU time reports individual
OpenROAD wall seconds and maximum RSS. Placement includes CTS and global
route. Detailed routing includes extraction. Costs exclude synthesis,
tree selection, proof, simulation and separate STA processes. Concurrent
runs shared the R80 host, so single-run wall differences are descriptive.
Each OpenROAD process used four threads for placement and five for
routing. The four physical runs overlapped.

## Reproduction

Run from the Cargo workspace. Archived checks use Python 3.10+ only.

```sh
python3 -B benchmarks/r81/test_distribution.py
python3 -B benchmarks/r81/decision.py | diff -u benchmarks/r81/table.md -
python3 -B benchmarks/r81/decision.py --json | diff -u benchmarks/r81/decisions.json -
```

For a fresh measurement use the [R80 replay](../r80/README.md) through
verification, [R79 tool versions](../r79/README.md), GNU time and a fresh
ignored output directory. The PDK argument names a directory holding the
files by basename. Reuse an R79 pdk directory or populate it using the
pinned downloader below. Set PATH and the library search path for
OpenROAD, OpenSTA and Yosys before running. The two builds below run
sequentially for convenience. Each builds both configurations concurrently.

```sh
set -e
work=$PWD/build/r81-replay
src=$PWD/build/r80-replay
mkdir -p "$work"
PYTHONPATH=benchmarks/r79 python3 -B -c 'import physical,sys; from pathlib import Path; physical.prepare(Path(sys.argv[1]), None)' "$work/pdk"
python3 -B benchmarks/r81/build.py "$src/timing" "$work/base" "$work/pdk"
python3 -B benchmarks/r81/views.py "$work/base"
python3 -B benchmarks/r81/build.py "$work/base" "$work/trial" "$work/pdk" --repair
python3 -B benchmarks/r81/views.py "$work/trial"
python3 -B benchmarks/r81/simulate.py "$src/verification" "$work/trial"
python3 -B benchmarks/r81/evidence.py "$work" "$work/observations.json.gz"
python3 -B benchmarks/r81/decision.py --input "$work/observations.json.gz"
python3 -B benchmarks/r81/decision.py --input "$work/observations.json.gz" --json
```

The collector validates the full endpoint reports and stores the first
20 per clock and check. Retain the work directory for ODB, SPEF,
detailed DRC reports and netlists. A new tool version can change
placement, top path identities and numerical results.

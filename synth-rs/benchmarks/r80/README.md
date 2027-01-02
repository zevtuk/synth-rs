# R80 · Industrial readiness review

**Release decision — limited two-state synthesis. Industrial signoff remains blocked.**
The [scorecard](scorecard.md) lists each workload, including every expected
rejection. [Evidence](evidence.json.gz) records commands, versions, input
and output SHA-256 hashes, proof logs, release tests, diagnostics, mapped
cell inventories, simulation results and timing reports. The separate
[CUDA samples](samples.json.gz) use the same executable and serial AIGs.

## What the ratings cover

- **Qualified** means the fixed case passed the gates of its stated profile.
  It says nothing about other widths, parameters, libraries or full language support.
- **Limited** means the available checks passed with an additional restriction
  such as an alternate oracle, a startup contract or an isolated device kernel.
- **Blocked** means the requested flow stops, proof is inconclusive or a
  required physical check fails. A correct rejection passes its regression
  test and still blocks synthesis of that workload.

The [37 release fixtures](../r12/matrix.json) exercise selected IEEE 1800-2017
RTL through native Rust and the slang adapter. The [release audit](../r26/audit.py)
requires mapping, simulation and proof on positive rows. The separate
[28 external probes](../r75/manifest.json) include the slow popcount stress
case. Verilator lint alone confers no credit. Gate observations must match
the source and mapped equivalence must pass. The one exception,
`lhs_concat_dynamic`, matches upstream Yosys assertions on both paths.
Icarus disagrees on source index evaluation. The slang proof for
`prim_max_tree` remains unknown. Guarded AXI and CVA6 regions, PicoRV32
attributes and native preprocessing still limit integration. These
denominators measure selected configurations, not language percentages.

## Correctness and timing boundaries

Each CLI pair uses fresh processes, tracing, no cover cache and identical
inputs to [R69](../r69/README.md). Require byte equality of every export
and stdout against the **current serial run**, including active mapped
UNSAT. Parallelism changes trial scheduling or proof preparation only.
Arithmetic uses P5 Nangate at 1 ns. The mapped bytes and proof logs also
match [R66](../r66/README.md), so its independent checks, library area
and OpenSTA delay apply.

Both SG13G2 Ibex exports changed since R69. Their new area comes from
a Yosys leaf inventory checked against the mapping report. [R64](../r64/README.md)
compares upstream Verilator with mapped and flattened Icarus simulations
for three 768-cycle traces each. Assert active-low reset and let it settle
before execution. Match initial unreset state and SRAM contents across
models. The testbench uses zero initialization. Internal stage proofs and
finite simulation leave unrestricted source-to-physical equivalence open.
There is no general four-state, CDC or arbitrary power-up guarantee.

Fresh [R65](../r65/README.md) OpenSTA checks use pin capacitance, the 20 ns
root and generated clock, and include latch and reset checks. Both fail.
The gated clock loads are 6.83 and 8.05 pF against a 0.30 pF limit.
The [R79](../r79/README.md) placement, CTS, routing and nominal extraction
data belong to the earlier assemblies. Those checks span typical and slow
cells with matching SRAMs, test inputs open or test enable low. No current
route, matched fast SRAM corner, min/max RC, variation, power grid,
independent DRC or LVS is qualified. Refresh routing before using endpoint
names or claiming a physical gain.

## Resource envelope and decisions

The host exposed 24 logical CPUs and about 15.6 GiB on a Ryzen 9 3900X
under WSL2. No extra cgroup CPU or memory limits were visible. CLI wall
and maximum RSS exclude preparation and independent verification. Each
R80 pair is a single observation on a shared host. Runs overlapped other
checks and resumed across interruptions. Use the repeated studies for
performance decisions. Memory reservations are estimates, not RSS limits.

- Arithmetic requests up to four trials with 512 MiB. [R68](../r68/README.md)
  measured 1.86–2.40× median speedup over one job with higher peak memory.
- Ibex requests four proof preparation workers with 64 MiB. Keep serial
  preparation as default given [R69](../r69/README.md)'s small incremental
  benefit. [R74](../r74/README.md) measured 1.317 to 4.268 designs/s for
  one to four workers on eight warm arithmetic jobs. Concurrent large
  builds and mixed-workload reservations remain unqualified.
- The optional [R72](../r72/README.md) probe compares every truth result
  against CPU, including 1,296 operand combinations. The table uses
  21 warm samples after one cold run. Checked time includes packing,
  transfers, launch, synchronization and verification. All merges in one
  batch give an optimistic bound on available parallelism. R73 stays
  deferred. There is no production GPU synthesis backend.

## Reproduce

The isolated checkout's tree matches commit
`1666db8109b42731611602546a34ebf11dc3d6d4` exactly. The R80 reporting
files were outside that snapshot. The Rust sources and Cargo manifests have the aggregate SHA-256
`73e83011ed1a031c1c37789b4c203612c5bb2d05eea319c2a819b8331f84db2a`
using [R66's environment function](../r66/measure.py). Use a clean checkout
including the R80 scripts or invoke them by absolute path from that revision.

Run from the Cargo workspace on Linux with the [R66 tools and pinned
Nangate file](../r66/README.md), Verilator, Icarus, Yosys, OpenSTA and
Python 3.10+. The original used an existing v9.1 installation and its
source checkout at build/slang. Use fresh ignored build directories.
The archive command checks that the checkout is clean.

```sh
set -e
bash crates/slang-sys/build-slang.sh
export SLANG_PREFIX="$PWD/build/install"
bash benchmarks/r26/release.sh slang
python3 -B benchmarks/r75/run.py build/external --check
out=build/r80-replay
python3 -B benchmarks/r80/replay.py . "$out" /path/to/Nangate.lib
for top in default icache; do
  python3 -B benchmarks/r80/verify.py . "$out" "$top" > "$out/$top.log"
done
python3 -B benchmarks/r80/archive.py . "$out"
# Optional device replay requires g++ and libcuda. Override --driver outside WSL.
python3 -B benchmarks/r72/measure.py "$out"
python3 -B benchmarks/r80/scorecard.py "$out"
```

For offline verification, no GPU or synthesis build is needed.

```sh
python3 -B benchmarks/r80/test_scorecard.py
python3 -B benchmarks/r80/scorecard.py | diff -u benchmarks/r80/scorecard.md -
```

The [execution plan](../../../docs/synth-rs/PLAN.md) schedules physical
repair, early prediction validation and proof coverage. Requalify changed
artifacts and retain negative controls before expanding any rating.

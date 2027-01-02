# R67 · Early setup and hold risk

**Use weighted bit-level rankings to investigate gated setup paths.** The
first word-level report arrives within three seconds, but it misses all
20 worst gated setup endpoints on both designs. Bitblast resolves carry
chains and fanout that word-level scores approximate. Keep the earlier
reports when AIG results arrive. Ranking can get worse after simplification.

## OpenSTA comparison

Each cell shows **depth-only hits → weighted hits** in a set of 20 distinct
OpenSTA endpoints. The total is out of 80 references per design. All 160
reference pins joined to a ranked endpoint at each stage, with **zero
unmatched**. Identity matching alone says nothing about the predicted rank.

| Design | Stage | Root setup | Root hold | Gated setup | Gated hold | Total |
|---|---|---:|---:|---:|---:|---:|
| Default | Word | 9 → 9 | 0 → 2 | 0 → 0 | 10 → 0 | 19 → 11 |
| Default | Bit | 10 → 10 | 0 → 0 | 0 → 19 | 10 → 0 | 20 → 29 |
| Default | AIG | 10 → 10 | 0 → 0 | 0 → 0 | 10 → 6 | 20 → 16 |
| Cache, held out | Word | 0 → 9 | 0 → 2 | 0 → 0 | 13 → 0 | 13 → 11 |
| Cache, held out | Bit | 0 → 9 | 0 → 0 | 0 → 20 | 13 → 10 | 13 → 39 |
| Cache, held out | AIG | 0 → 0 | 0 → 0 | 0 → 0 | 13 → 9 | 13 → 9 |

* The worst gated setup pin on the cache top, `__synth_logic._u55246.ff/D`,
  maps to `reg:s5712[33]` at `ibex_id_stage.sv:453:5`. Its weighted rank
  goes from 1,987 to 1 to 71. The bit path includes 131 XORs and 40 muxes.
* The worst root setup path ends at the cache bank enable
  `__synth_sram1.ram/A_MEN`. Its weighted ranks are 34, 34 and 130.
  The worst gated hold endpoint also misses all three top-20 lists.
  The R65 clock load and slew violations remain unresolved. Continue to use
  [OpenSTA](../r65/README.md) for timing decisions.
* As a separate calibration experiment, choose the better model per stage,
  clock and check on **default only**, keeping depth on ties. Bit-level
  selection scores 39/80 on default and 33/80 on the held-out cache top,
  below the fixed weighted model's 39/80 there. No such choice is applied
  automatically. These two variants share RTL and cannot establish
  generalization to unrelated cores.
* The join found 2,158 and 2,542 ranked register IDs respectively. One
  additional cache register, `reg:s2055[0]`, has no reachable launch at bit
  or AIG level. It is outside the OpenSTA reference sets.

## When the warning appears

| Design | Verified wall | Peak MiB | First weighted report | Weighted time, all stages | Depth time, all stages | Paired extra |
|---|---:|---:|---:|---:|---:|---:|
| Default | 70.40 s | 723 | 2.935 s (4.18%) | 150.1 ms | 142.3 ms | 7.8 ms |
| Cache | 83.32 s | 789 | 2.988 s (3.55%) | 170.8 ms | 164.7 ms | 7.6 ms |

These are medians. First report time runs from script entry to completion
of the first word report. Only runs with the indicated model first contribute
to that model's first-warning statistic (three weighted, two depth).
Percentages use launch-through-exit wall time including both models,
intermediate exports and explicit equivalence rechecks. Paired extra is
the median within-run command-time difference. It ranges from 5.3 to
8.9 ms on default and 4.8 to 12.6 ms on cache. This measures reporting
cost directly, without claiming an end-to-end speedup. Verified netlists
and proof reports were identical with and without prediction.

## Use the predictor

Run from the Cargo workspace after building the release CLI.

```sh
target/release/synth-rs -p 'read_verilog examples/timing.sv; synth -frontend native; report_paths 5; bitblast; report_paths 5; aig; report_paths 5; equiv'
```

`report_paths [N|all] [-depth]` is read-only. It reports the active stage
after synthesis and before mapping. The default limit is 20 per capture
group and check. Use `all` for a later join to external clock constraints.
Choose `-depth` to count logic levels. Higher scores rank first for setup
and lower scores first for hold. A stable endpoint ID breaks ties.
The numbers are structural scores. They cannot establish slack, timing
closure, CDC safety or functional sensitization. No score feeds back into
candidate selection, pruning, formal checks or export.

The [implementation](../../crates/cli/src/paths.rs) propagates the longest
and shortest source-reachable paths independently in topological order.
Q outputs and external inputs launch paths. D, enable and external outputs
capture them. D and enable compete for a single state endpoint. Latch data
and SRAM pins terminate paths at the open logic boundary. Their outputs
start new paths. Generated clocks keep separate names. No combinational
path crosses storage. Constant-only endpoints appear as `R67_SKIP`.

* Depth assigns one unit per operator and zero to wiring.
* Weighted scoring adds the floor of log₂ of the driven load count at
  each step, including the endpoint connection. Wiring has zero intrinsic
  cost. Inverters cost 1, ordinary logic 2 and muxes and XORs 4. Repeated
  muxes accumulate along a priority chain. With L equal to the floor of
  log₂ of the widest operand, reductions and comparisons cost 2 + 2L,
  additions, subtraction, negation and shifts cost 4 + 4L, and multiplication
  costs 8 + 8L. These fixed heuristics were set before scoring either top.
* Word paths approximate a vector as one node. All sink bits of one word
  receive the same score and a vector launch uses `[*]`. Slices and
  concatenations can introduce false dependencies. Bitblast resolves the
  individual gates and connections. The AIG uses AND nodes and treats
  complemented edges as free. Neither representation models physical sizing.
* The R64 mapping library has no combinational delay tables for this pass.
  Fanout counts approximate load. There is no cell or wire delay calibration,
  clock insertion or skew model, I/O delay model, transparent time borrowing,
  SRAM timing arcs, reset recovery/removal or false-path analysis.
  Clock skew on the overloaded Ibex gate can dominate short paths.
  Reported launch clocks describe the selected path, without a constraint
  on which clock pairs are synchronous.

### Tab-separated output

```text
R67_V1 stage model check capture rank endpoint score launch launch_clock file:line:column ff_id contributors
```

`R67_INFO` lists assumptions. A missing source or unknown clock uses `?`.
The location is the endpoint's source when available. Contributors count
operators by operand width and show the maximum load count on the chosen
path. A register ID such as `reg:s3[0]` uses the word Q signal and LSB-first
index that bitblast preserves. Bit and AIG rows add the bit DFF cell ID used
by the sequential mapper. Names remain comparable along the measured flow
for a fixed elaboration. Re-elaboration, state recoding or pruning may change
the boundary. An ID is not a permanent cross-revision source identifier.

## Reproduce the comparison

Use the [R66 Linux environment](../r66/README.md), the [R64 assemblies](../r64/README.md)
and the default 20 ns [R65 scenario](../r65/README.md). OpenSTA 3.2.0
was used for the JSON reports. The final two commands rebuild the summary
from the archived data offline.

```sh
export SLANG_PREFIX="$PWD/build/install"
cargo build --locked --release -p synth-rs-cli --features slang
python3 -B benchmarks/r67/test_paths.py --slang
python3 -B benchmarks/r67/run_paths.py --out build/r67
python3 -B benchmarks/r67/score.py build/r67 > build/r67/reference.json
python3 -B benchmarks/r67/score.py benchmarks/r67 > build/r67-replay.json
diff -u benchmarks/r67/reference.json build/r67-replay.json
```

[Host and build hashes](host.json), [default samples](default.json.gz),
[held-out cache samples](icache.json.gz) and [rank comparisons](reference.json)
include the paired timings, representative reports, reference pins, constraints
and library digests. Each case runs a traced report-free control followed by
five fresh CLI processes. Each process runs both models at all three stages,
alternating order by process. Report times include printing every endpoint.
We compare the sorted report records for stability, then check all four
export hashes and remaining stdout against the control. The mapped file
must match R64 and the flat assembly must match R65. No benchmark-specific
shortcuts bypass proof rechecks.

[OpenSTA](top.tcl) extracts 20 distinct endpoints per clock group for each
of max and min timing. The [scorer](score.py) checks uniqueness and slack
ordering. For this SDC it merges external I/O, the low latch, SRAMs and
`clk_i` into root, and assigns `__synth_latch0_clk` to gated. R64 DFF D pins
map through the bit cell ID. Top-level ports, the latch D pin and supported
RAM input pins use the actual R64 wrapper connections. Unknown pin types
stay unmatched. Each reference rank is one-based in the full prediction
list. Null ranks indicate unmatched references. A matched endpoint below
rank 20 is still a miss. Recall is the intersection size divided by 20,
including unmatched references. No ranking weights were fitted to these
results.

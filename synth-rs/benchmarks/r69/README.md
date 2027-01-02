# R69 · Reuse repeated AIG lift proofs

**Decision.** Reuse exact local proof constructions by default. Prepare
them serially unless requested otherwise. This removed 16.38 seconds from
the default Ibex compile and 17.19 seconds from the cache configuration.
Four workers saved less than another half second at the median and lost
to serial on one cache run. Keep the worker option for experiments.

## End-to-end results

Wall seconds are medians of five untraced verified compiles. The last column
is the median of paired original-to-optimized serial ratios. Both optimized
modes use the same release executable. The original is the preserved R68
build. The Ryzen 9 3900X host exposes 12 physical cores and 24 logical CPUs.

| Design | Original serial | Optimized serial | Four requested | Serial speedup |
|---|---:|---:|---:|---:|
| Default Ibex | 67.768 | 51.385 | 51.014 | 1.319× |
| Cache Ibex | 81.380 | 64.188 | 63.689 | 1.264× |
| Add 32 | 0.931 | 0.958 | 0.957 | 0.968× |
| ALU 32 | 2.626 | 2.665 | 2.647 | 0.986× |
| Add 128 | 2.850 | 2.901 | 2.893 | 0.983× |
| ALU 128 | 13.535 | 13.789 | 13.763 | 0.982× |

The arithmetic cases did not use the shortcut or start proof workers.
The optimized serial build was about 1–3% slower on these controls.
The largest median increase was 0.254 seconds on ALU 128. The runs do
not isolate a cause for this regression. Candidate parallelism was disabled
for every variant so these comparisons exclude the [R68](../r68/README.md)
candidate speedups.

| Ibex case | CPU seconds, original / serial / four | Peak MiB, original / serial / four | Lift seconds, traced warm-ups | Avoided constructions |
|---|---:|---:|---:|---:|
| Default | 67.72 / 51.33 / 51.12 | 723.6 / 723.7 / 733.9 | 29.48 / 10.11 / 9.50 | 3,678,863 of 3,703,944 |
| Cache | 81.33 / 64.15 / 63.83 | 788.7 / 788.5 / 797.8 | 32.50 / 11.08 / 10.51 | 3,977,449 of 4,003,874 |

Four workers improved paired median wall time over optimized serial by
less than 1% on each top. The default top took 50.91–51.15 seconds with
four workers versus 51.30–51.80 serial. Cache took 63.52–68.76 versus
64.12–65.67. After reuse there is little parallel work left in cut
preparation. In the default traced run 114 parallel batches spent 1.28
worker-seconds in total. The more expensive verification and solver work
remains ordered.

## Correctness checks

All 108 benchmark processes matched R66 stdout and export hashes.
The default and cache tops retained 26,997 and 28,385 SAT queries
respectively. The ordered audit includes outcomes, solver work and the
remaining decision, conflict and learned-literal limits at every query.
With zero decisions available the default top stopped on cell 0 with
`E_LIMIT` and SAT unknown. The original, serial, one MiB fallback and
four-lane paths gave the same diagnostic and preserved the previous file.

Rust tests force exhaustion late in a 65,536-cell proof, exercise an
unretained formula with a full cache, distinguish aliased pins and
require replay of a spurious local SAT witness after thousands of hits.
They also check that incorrect graph or register wiring still yields a
counterexample and that nested work stays serial.

## Why this stage

On the [R66 default Ibex trace](../r66/README.md), lift verification took
29.48 of 68.12 script seconds. Just 0.27 s of the lift time was SAT work.
The exact formula cache answered 3,678,873 of 3,703,944 requests after
miter construction and CNF generation. Halving the entire stage could
save 14.74 s and give 1 / (1 − 0.5 × 29.48 / 68.12) ≈ 1.28× overall.
The same calculation for cover selection gave 7.76 s saved. This made
repeated lift preparation the first target. Larger gains are possible if more than half the stage time disappears.

## Implementation and limits

The [partition checker](../../crates/passes/src/aig/partition.rs) still
validates graph projection before local induction. It describes each local
comparison with a recipe containing the gate type, ordered and aliased pins,
the output literal, local wires, constants and ordered AND definitions with
both fanin polarities. Local IDs follow the original ascending allocation
order. The recipe is the complete input to the miter builder. Identical
recipes therefore build identical asserted disagreement formulas. Hash
collisions still require structural equality.

* On a miss, use the existing [exact CNF cache](../../crates/passes/src/equiv/partitions.rs)
  and the remaining SAT limits. Only a retained UNSAT formula authorizes
  a recipe hit. Formulas exceeding the 4,096 variable or cumulative
  1,500,000 clause cache limits cannot introduce shortcut entries.
  Keep up to 16,384 recipes for one lift. On overflow the normal CNF path
  remains available. No entries cross independent rechecks.
* A hit accounts for one partition and one reuse. A SAT answer still
  requires full replay. A solver limit still returns UNKNOWN through
  `E_LIMIT` and blocks export. No fresh per-worker SAT allowances exist.
* `--proof-jobs N [--memory-mib N]` precedes `--trace`, `--profile` or
  `-p`. Both arguments are positive integers. The default is one job.
  At 65,536 cells or above, workers can prepare immutable chunks of 8,192
  cells. The [R68 scheduler](../../crates/passes/src/budget.rs) reserves
  16 MiB per lane including its stack. The allowance applies to extra
  preparation workspaces and cannot cap total process RSS. Fewer than
  two reservations, a small design or an existing candidate stage keeps
  work inline. The caller alone updates caches, invokes the solver and
  processes results in input order. A failed local check discards later
  speculative recipes. `synth_auto -jobs` remains the separate outer
  candidate limit. Nested preparation cannot start another worker group.
* With `--trace`, the size of each `lift.recipe_hits` marker counts the
  local comparisons that avoided rebuilding a miter. Lift time includes
  nested worker intervals once. Join time overlaps worker execution.

## Reproduce

Use the [R66 environment](../r66/README.md), including its pinned Nangate
library. Save the unmodified R68 release binary before updating, then
run in the Cargo workspace with the same toolchain and slang installation.
The measured baseline binary hash matches [R68](../r68/host.json).
The pre-optimization lift implementation is also present at Git base
`52c07b8` under `synth-rs/crates/passes/src/aig/partition.rs`.

```sh
export SLANG_PREFIX="$PWD/build/install"
cargo build --locked --release -p synth-rs-cli --features slang
python3 -B benchmarks/r69/measure_lift.py --original /path/to/r68 --lib /path/to/Nangate.lib --out build/r69
python3 -B benchmarks/r69/check.py --ibex --original /path/to/r68
python3 -B benchmarks/r69/audit_queries.py build/r69 --original /path/to/r68
python3 -B benchmarks/r69/report.py build/r69 > build/r69/reference.json
```

Replay the checked-in summaries without the original executable or CAD tools.

```sh
python3 -B benchmarks/r69/report.py benchmarks/r69 | diff -u benchmarks/r69/reference.json -
```

[Host manifest](host.json) records both executable hashes, optimized source
digest, build, affinity, CPU and toolchain. All three variants use the
same [R66 scripts](../r66/measure.py), including explicit rechecks, export
and process exit. Arithmetic controls fix candidate execution to one job.
Parallel means four requested proof lanes and 64 MiB. Each design runs
all six permutations of the three variants, one process at a time.
The first permutation is a traced warm-up. The remaining five are plain
timed runs. Use the [raw default](default.json.gz), [cache](icache.json.gz),
[add 32](add-32.json.gz), [ALU 32](alu-32.json.gz), [add 128](add-128.json.gz)
and [ALU 128](alu-128.json.gz) samples to inspect individual measurements.
[Summary](reference.json) arrays give minimum, median and maximum.
Speedups are paired ratios. The single traced pass per variant explains
where time went. Wall, CPU and peak RSS use the untraced measurements.

The [per-query audit](audit_queries.py) reruns both tops separately with
`--profile`. It strips only elapsed time from each command, SAT query and
propagation record, then compares the complete ordered records byte for
byte and retains [counts and digests](queries.json). Export and stdout
hashes must also match. R69 reuses the R66 independent simulation and STA
evidence for byte-identical outputs. It does not address R65 clock loading,
timing violations or the existing reset and storage assumptions.

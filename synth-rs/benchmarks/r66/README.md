# R66 · Time to one verified netlist

**Decision.** Measure repeated proof preparation before adding workers to
Ibex. AIG lift verification accounts for 40–43% of the script, with very
little of that time in SAT search. The clearest CPU opportunity is evaluating
two mapping candidates concurrently. R67 remains the next milestone for
early circuit timing warnings. R66 changes instrumentation only.

The [R65](../r65/README.md) base was `52c07b8` with the R66 instrumentation
in this change. The test host had a Ryzen 9 3900X with 12 cores and 24 hardware
threads, 15.6 GiB visible RAM, Ubuntu 26.04 under WSL2 and no additional
cgroup CPU or memory limit. Release builds used Rust 1.101.0 and slang 9.1.

## Ibex

Plain CLI seconds show the median and range of five runs. Other columns
are medians. Stage times are exclusive contributions to the traced chain.

| Design | CLI seconds | CPU seconds | Peak MiB | Trace overhead | Outside script | Proof lift | Cover selection |
|---|---:|---:|---:|---:|---:|---:|---:|
| Core | 59.63 (59.61–60.22) | 59.58 | 647 | +0.003% | 38 ms | 25.84 s | 13.11 s |
| Default top | 68.03 (67.48–71.16) | 67.99 | 723 | +0.165% | 42 ms | 29.48 s | 15.51 s |
| Cache top | 80.87 (80.70–81.04) | 80.81 | 788 | +0.077% | 41 ms | 32.58 s | 24.08 s |

CPU and wall time track closely. No candidate workers ran on these scripts.
Traced script lengths were 59.60, 68.12 and 80.90 seconds. Intermediate
dumps cost 1.56, 1.75 and 1.79 seconds respectively. Both explicit `equiv`
commands together took 11.09, 12.53 and 13.58 seconds, including nested
work already counted above. Retain both checks.

## Which change could reduce latency?

These estimates use traced medians, fixed workloads and zero extra overhead.
Each line is a separate experiment. The mapping trials include proof lifting,
so their potential savings overlap.

| Experiment | Core saved | Default saved | Cache saved |
|---|---:|---:|---:|
| Halve exclusive lift verification time | 12.92 s | 14.74 s | 16.29 s |
| Fully overlap the two cover trials | 10.92 s | 12.47 s | 14.02 s |
| Halve cover selection time | 6.56 s | 7.76 s | 12.04 s |
| Halve all SAT initialization and search time | 1.39 s | 1.43 s | 1.43 s |

1. **First investigate repeated partition preparation.** Lift verification
   consumes 40–43% of the serial path. On the default top, 3,678,873 of
   3,703,944 lift requests hit the exact cache, but [partition checking](../../crates/passes/src/equiv/partitions.rs)
   constructs the [local miter](../../crates/passes/src/aig/partition.rs)
   and disagreement CNF before lookup. Only 0.27 seconds of the 29.48 seconds
   were spent inside the solver. Instrument construction, lookup and boundary
   work separately before implementing reuse. The hit ratio measures repeated
   formulas. It cannot tell how much time an earlier lookup would actually save.
   Halving the entire stage would give about 1.28× on the default top.
   Require exact structural equality, stable obligation order and unchanged
   budgets, counterexamples, UNKNOWN behavior and rechecks.
2. **The largest identified independent Ibex work is the pair of mapping
   trials.** After recovering an alternative, [the mapper](../../crates/passes/src/techmap/sequential.rs)
   can build and verify each candidate against the same immutable inputs
   before selection. Together these intervals cost 21.95, 25.16 and 28.18 s
   (35–37% of script time). Only the shorter branch could be hidden.
   Preserve the primary error and alternate limit rules, compare results in
   order and budget for two live proof workspaces. Re-measure after reuse
   improvements before committing memory to parallelism.
3. Cover selection grows by 8.57 seconds between the tops. Profile its
   dependencies before splitting it across workers. Defer GPU work. Even
   removing all solver time saves under three seconds per Ibex run, and no
   transfer-inclusive speedup has been demonstrated.

## Existing arithmetic parallelism

The table compares one and three jobs. Speedup is the median of paired
plain process ratios. The independent work share is the median fraction
of the serial script spent evaluating ripple, prefix and hybrid candidates.
The fourth ALU candidate runs separately at this worker limit.

| P5 control | Plain seconds 1 → 3 | Paired speedup | Peak MiB 1 → 3 | Independent share | Trace overhead 1 → 3 | Complete qualification |
|---|---:|---:|---:|---:|---:|---:|
| Add 32 | 0.946 → 0.505 | 1.85× | 33.6 → 50.6 | 86.6% | −0.71% → +0.20% | 1.80 s |
| ALU 32 | 2.613 → 1.503 | 1.72× | 42.1 → 80.5 | 75.3% | −0.42% → +3.02% | 3.42 s |
| Add 128 | 2.824 → 1.499 | 1.87× | 50.4 → 98.9 | 89.2% | +0.45% → +0.29% | 3.94 s |
| ALU 128 | 13.324 → 7.456 | 1.78× | 83.5 → 192.2 | 74.7% | +0.46% → +3.60% | 15.05 s |

The largest observed batch was the 128-bit ALU's first three candidates.
The caller spent 4.49 seconds in joins and early workers finished a combined
2.72 seconds before the last one. The parallel speedup exceeds observed
run-to-run variation on every control. Treat small or negative overhead
estimates as noise. Memory increases by 1.51–2.30×. These gains apply to
candidate search only. All four controls passed independent simulation,
ABC equivalence and STA. The archive includes area and delay per design.

The original driver read whole Ibex netlists into Python. The child process
inherited a 79.23 MiB peak floor on smaller workloads. After switching to
streaming hashes, we repeated Add 32, ALU 32 and Add 128 from a fresh driver
and used those complete replacements in the archive. The binary, inputs,
scripts and exports matched. Independent GNU time serial peaks agreed with
the corrected medians to within 1%. Run small cases first to avoid this bias.

## Independent checks and remaining failures

All measured stdout and export hashes matched their respective warm-ups.
No extra diagnostics appeared. Every traced schedule reconciled to its
script clock. The complete qualification run is a separate observation.

| Design | Input prep in paired driver | Flatten and audit | Replay | STA and coverage | Complete qualification |
|---|---:|---:|---:|---:|---:|
| Core | 0.017 s | — | 74.65 s | — | 135.28 s |
| Default top | 0.052 s | 6.67 s | 30.24 s | 6.54 s | 111.54 s |
| Cache top | 0.054 s | 7.39 s | 38.90 s | 9.24 s | 137.82 s |

Core replay passed one directed and four seeded programs on word, bit,
AIG and mapped exports. Each top passed one directed and two seeded programs
on mapped and flattened exports. R64 area checks measured 457,286.86 and
794,302.67 µm² respectively. The [R65 constraints](../r65/README.md)
still produce 5/8 and 29/56 negative slack reports, with clock-gate load
and slew violations on both tops. No STA claim is made for the educational
core library. Existing reset and storage assumptions remain in force.

## Reproduce

From the Cargo workspace on Linux, use Python 3.10+, the [slang build](../../crates/slang-sys/build-slang.sh),
the [R64 tools](../r64/README.md), [OpenSTA](../r65/README.md) on PATH,
GNU time, Yosys with ABC and the [P5](../RUNTIME.md) Nangate library with SHA-256
`8d540a4d4cf6d09d27c87ad067857a9c0c2eeb023ab7a56e058cd3113db4e9b1`.
The driver checks the library and uses the pinned Ibex and SG13G2 archives.
Choose fresh output directories. Keep the build and tools unchanged between steps.

```sh
export SLANG_PREFIX="$PWD/build/install"
cargo build --locked --release -p synth-rs-cli --features slang
python3 -B benchmarks/r66/test_spans.py
python3 -B benchmarks/r66/measure.py build/r66 --lib /path/to/Nangate.lib
python3 -B benchmarks/r66/qualification.py build/r66
python3 -B benchmarks/r66/report.py build/r66 build/r66-results --dags
```

For a smaller experiment pass the same `--case` to both drivers.
Only `measure.py` accepts `--repeats`. To audit the archived data offline
and expand the task graphs without a compiler, libraries or EDA tools, run

```sh
python3 -B benchmarks/r66/report.py benchmarks/r66/samples.json.gz build/r66-replay --dags
diff -u benchmarks/r66/reference.json build/r66-replay/reference.json
```

[samples.json.gz](samples.json.gz) contains Python and tool versions, OS,
CPU topology and affinity, memory and cgroup limits, build flags, binary hash,
Git base and a SHA-256 digest of the source manifest. The manifest hashes
workspace-relative paths under `crates` plus Cargo.toml and Cargo.lock,
including uncommitted files outside Git's ignore rules. Each design records
inputs, scripts, exported file hashes, shared stdout, raw traces and wait4 samples.
[reference.json](reference.json) uses min, median and max in that order.
Individual command and exclusive stage entries are medians, so rounded
entries need not sum to the median. The analyzer reconciles every run in ns.

## What the clocks include

* Measure one process at a time from launch through exit. Include file I/O,
  intermediate exports, existing proof budgets, explicit rechecks and teardown.
  Ibex uses the R31 scripts with the extended core library or R64 SG13G2 top
  bindings. R65 timing constraints apply only during independent top qualification.
  P5 uses its original SDC and changes only the candidate job limit.
* Sample zero is a separate untraced warm-up per job count. Each subsequent
  round runs plain then traced in ascending job order within each mode. Reverse
  the full order on even rounds. Each process starts with empty compiler caches.
  The OS page cache is uncontrolled. No forced cold-disk or batch-throughput claim.
* Compare all stdout and output bytes to the first warm-up, reject unexpected
  stderr and require the mapped UNSAT report. Compare traced proof work across
  job counts. Paired overhead is traced wall divided by plain wall minus one.
  It includes stderr I/O. It cannot measure the cost of dormant instrumentation
  relative to a different build. Peak RSS and minor faults are process-level
  memory pressure indicators. They cannot identify individual allocations.
* Qualification is a fresh serial run per design including preparation and
  untraced synthesis, followed by independent checks on matching export hashes.
  P5 runs Yosys, Icarus, ABC equivalence and OpenSTA. Core simulation checks
  all four exports against upstream RTL. Tops include Yosys flattening and area
  audit, directed and seeded RTL replay against hierarchical and flat exports,
  and R65 timing with coverage and topology checks. Stage times include the
  respective wrappers. The preparatory clock in the paired driver covers
  input generation and library setup. Never add the qualification total to CLI time.

## Trace contract

`synth-rs --trace -p '...'` emits whitespace-delimited completion records
on stderr. `--profile` retains the separate M10 per-query format.

```text
R66_V1 id parent thread start_ns end_ns name size partitions hits queries decisions conflicts sat_ns
```

IDs are process-local. Parent zero identifies the script. Timestamps use
a common monotonic origin. Size is script bytes, command ordinal, worker count
for batches, file count for frontends, bits for lifts and word proofs, cells for
bit construction, nodes for cut selection, instances for mapped proofs or zero
when unused. Counters accrue only to the innermost active span. SAT time includes
initialization and search. It is part of the enclosing time. Uncached partitions
are requests minus exact CNF cache hits within each proof. Cache size limits
and independent rechecks prevent interpreting this as globally distinct formulas.

The expanded DAG uses zero-based task IDs and `after` dependencies. Tasks
reference raw span IDs for thread, size and work counters. Split serial parents
around children. At each parallel batch, each lane has its own observed
fork-to-start delay. Resume after the last worker exits, including the remaining
synchronization tail. Joins overlap worker execution. Record caller wait and
each early finisher's gap separately. Neither is additional critical time.
The longest weighted predecessor chain must equal the script duration exactly.
The outside gap covers launch, trace setup, final logging and teardown.
Worker elapsed work can overlap and includes preemption. Process CPU comes
from wait4. The graph describes the instrumented schedule and cannot infer
hidden dependencies or distinguish OS scheduling delay from dispatch overhead.

# Synthesis performance and ASIC readiness plan

**[R83](../../synth-rs/benchmarks/r83/README.md) is complete.** Slang now passes the OpenTitan `prim_max_tree` check within the original SAT limits. Native preprocessing remains open. [R82](../../synth-rs/benchmarks/r82/README.md) found no additional top-20 bit hits with either load adjustment. Keep path ranking advisory. [R81](../../synth-rs/benchmarks/r81/README.md) retained the two original Ibex assemblies after faster reset release violated removal and the buffered ICache route produced shorts. [R80](../../synth-rs/benchmarks/r80/scorecard.md) qualifies selected synthesis cases and leaves signoff blocked. [R79](../../synth-rs/benchmarks/r79/README.md) measured both Ibex configurations through detailed routing and nominal extraction. Timing and electrical checks still fail and the cache route has a spacing violation. [R78](../../synth-rs/benchmarks/r78/README.md) qualified two AXI package probes. The AXI interface and CVA6 FIFO still require review of guarded user calls and macros. [R77](../../synth-rs/benchmarks/r77/README.md) verified dynamic packed destinations in simultaneous assignments against the Yosys regression. [R76](../../synth-rs/benchmarks/r76/README.md) verified structural array drivers and bounded reads on both frontend paths. [R75](../../synth-rs/benchmarks/r75/matrix.md) also identifies directive handling, package parsing and guarded regions as priorities for integration. [R74](../../synth-rs/benchmarks/r74/README.md) reduced warm Ibex latency and measured independent builds under a shared memory budget. Keep reuse opt-in. [R72](../../synth-rs/benchmarks/r72/README.md) found no crossover on the RTX 2080 Ti for two-leaf cut truth tables. R73 is deferred pending evidence of a more profitable kernel. [R71](../../synth-rs/benchmarks/r71/README.md) improved screening on fixed rising-edge boundaries. Keep parallel trial scoring optional given the mixed gains and higher peak memory on full rebuilds. [R70](../../synth-rs/benchmarks/r70/README.md) cleared both selected overloads on each Ibex top. Setup, hold and removal still fail at 20 ns. [R69](../../synth-rs/benchmarks/r69/README.md) reduced verified Ibex synthesis time through serial reuse. Keep bounded parallel preparation optional. [R66 measurements](../../synth-rs/benchmarks/r66/README.md) identify repeated proof preparation and independent mapping trials as runtime priorities. [R67 measurements](../../synth-rs/benchmarks/r67/README.md) support investigating weighted bit-level gated setup rankings. Word and hold recall remain limited. Keep the predictor advisory.

[FEATURES.json](FEATURES.json) holds the current feature assessment, ordered milestones, acceptance criteria and evidence. The baseline is [R65](../../synth-rs/benchmarks/r65/README.md) at `52c07b8`. Execute one at a time.

## How to check progress

Run from the repository root with Python 3.10 or later.

```sh
python3 docs/synth-rs/features.py next
python3 docs/synth-rs/features.py list
python3 docs/synth-rs/features.py R67
python3 docs/synth-rs/features.py SV27
python3 docs/synth-rs/features.py check
```

Feature IDs are stable. `SV` describes the two synth-rs frontend paths, `PERF` covers compiler performance, `TIM` covers circuit timing, and `ASIC` covers implementation and verification. The slang column includes the adapter and shared lowering. A feature may have several follow-ups. References beginning with `matrix:` point to IDs in the [R12 fixture matrix](../../synth-rs/benchmarks/r12/matrix.json). Other paths are relative to the repository root. Evidence may document a restriction or an expected failure.

1. Select the first open milestone. Mark it `active`. If measurements change priorities, reorder the remaining entries and record the reason. Keep the IDs.
2. After each improvement, update only the affected support ratings, scope, remaining gap and evidence. Retain the previous baseline in Git. Add regression cases for accepted and rejected boundaries. Split broad steps into smaller IDs when needed.
3. Mark a milestone `done` with a tracked results file covering its acceptance checks. Record the tested revision, commands, inputs, hardware, measurements, remaining failures and decision. For `deferred`, add evidence explaining why and a `revisit` condition. Set the R72 `decision` to `go` or `defer`. A defer decision also defers R73. Finishing a milestone leaves unrelated feature gaps open.
4. Run `check` and review `next`. The checker validates links, workflow and coverage of the inventory. Reviewers assess whether evidence supports the claims.

## Two critical paths

| Question | First observation | Later validation | Decision |
|---|---|---|---|
| What delays synthesis completion? | Timestamped compiler tasks and their dependencies | Wall time, peak memory and CPU utilization on the same inputs | Remove repeated work, shorten serial tasks or distribute independent work |
| What limits the synthesized clock? | Source-linked word-level endpoint rankings | Re-rank after bitblast, AIG and mapping, then compare with OpenSTA | Repair loads and focus logic optimization on paths that stay critical |

The [P5 study](../../synth-rs/benchmarks/RUNTIME.md) already demonstrated CPU candidate parallelism on small arithmetic designs. Its three-worker comparison against P4 also increased median peak memory by 2.12×. The R66 Ibex flow ran serially. [R65](../../synth-rs/benchmarks/r65/README.md) found an overloaded clock gate on both tops. Treat clock distribution and data depth separately when interpreting those paths.

## R66 execution checklist

**Deliverable.** A reproducible benchmark harness, versioned machine-readable trace and short decision report. Extend [the CLI profiler](../../synth-rs/crates/cli/src/profile.rs) and [existing analysis utilities](../../synth-rs/benchmarks/profiling.py). Preserve the existing trace format for current consumers. No compiler optimization is required to establish the baseline.

| Workload | Reason | Comparison |
|---|---|---|
| P5 adder and ALU at 32 and 128 bits | Detect overhead on small work and reuse the candidate scheduler | Existing serial and parallel candidate modes with the same constraints |
| R31 default Ibex core | Expose frontend, lowering and partition costs | Fixed slang source, parameters, reset contract and proof budgets |
| R64 default and cache-enabled Ibex tops | Measure one large compile with and without macro traffic | Same standard cells, storage contracts and explicit equivalence rechecks within each row |

1. Freeze inputs. Record binary and source hashes, compiler flags, library and constraint digests, worker settings, CPU topology, memory limit, OS and tool versions. Distinguish wall time for one design from throughput for a batch.
2. Measure a fresh release CLI process from launch through verified export and exit. Keep the exact synthesis script, including proof rechecks, identical across paired runs. Separately report the cost of preparing libraries, intermediate dumps, Yosys flattening, independent simulation and OpenSTA. Include a second total for the complete qualification run.
3. Record nested monotonic spans for frontend, import, validation, word lowering, bitblast, AIG, cover, mapping, proof work and export. Include parent and dependency IDs, worker ID, input size, cache hits, unique partitions and SAT work. Attribute nested proof time once. Record peak RSS and CPU time per process, plus queueing, synchronization and idle time where observable.
4. Compute the longest chain of dependent tasks, including waits that block completion. Retain the unattributed gap to measured elapsed time. Avoid adding overlapping worker durations. Report work per task, available concurrency, allocation pressure and memory peaks. Validate the calculation on a synthetic fork/join trace with a known answer.
5. Start with one warm-up and five measured runs per variant, alternating order with no competing benchmark jobs. Retain raw samples, median and range. Separate cold and warm cache conditions. Increase repetitions if the apparent gain is comparable to run-to-run variation.
6. Rank candidates by estimated seconds saved per verified compile. For elapsed fraction `f` and local acceleration `s`, the optimistic speedup is `1 / ((1 - f) + f / s)` before extra overhead. Use the dependency graph to confirm a local speedup shortens the whole run. Publish a recommendation, including alternatives rejected for memory, risk or insufficient impact.

## Execution order and decisions

| Step | Work | Evidence needed to move forward |
|---|---|---|
| R66 | [Measured verified synthesis](../../synth-rs/benchmarks/r66/README.md) | Measured serial bottleneck, parallel opportunity, memory cost |
| R67 | [Early path rankings](../../synth-rs/benchmarks/r67/README.md) | Accuracy versus depth-only and time to first useful warning |
| R68 | [Bounded CPU scheduling](../../synth-rs/benchmarks/r68/README.md) | 1, 2, 4 and 12 jobs with memory pressure probes |
| R69 | [Reuse exact AIG lift comparisons](../../synth-rs/benchmarks/r69/README.md) | Serial and parallel runs with ordered SAT audits and arithmetic controls |
| R70 | [Repair clock and data fanout](../../synth-rs/benchmarks/r70/README.md) | Matched R65 reports, sink connectivity, equivalence and replay |
| R71 | [Parallelize independent mapping trials](../../synth-rs/benchmarks/r71/README.md) | Deterministic selection and incremental versus full timing agreement |
| R72 | [Measure GPU feasibility](../../synth-rs/benchmarks/r72/README.md) | No crossover through 1,048,576 jobs on either Ibex graph |
| R73 | Deferred GPU qualification | Revisit after verified savings at realistic batch sizes |
| R74 | [Reuse work across builds](../../synth-rs/benchmarks/r74/README.md) | 1.47× warm Ibex speedup, full miss after an edit, 4.27 arithmetic designs/s at four jobs |
| R75 | [Measure external RTL compatibility](../../synth-rs/benchmarks/r75/README.md) | 28 configurations across seven projects with first blockers ranked by reach |
| R76 | [Structural arrays and bounded reads](../../synth-rs/benchmarks/r76/README.md) | Native mem_port passes, 4×8 and 16×8 banks match inferred cell area |
| R77 | [Dynamic packed destinations](../../synth-rs/benchmarks/r77/README.md) | Both paths pass the upstream assertions and match explicit arithmetic delay and area |
| R78 | [Diagnostic guards and AXI integration](../../synth-rs/benchmarks/r78/README.md) | AXI response and increment pass via slang. Inout, CDC and general X/Z remain open |
| R79 | [Physical timing correlation](../../synth-rs/benchmarks/r79/table.md) | Two corners, two modes and five stages per Ibex configuration. Keep early predictions advisory |
| R80 | [Industrial readiness scorecard](../../synth-rs/benchmarks/r80/README.md) | 37 release fixtures and 28 external probes per frontend, six CPU pairs and an isolated CUDA probe |
| R81 | [Refresh routing and repair overloaded nets](../../synth-rs/benchmarks/r81/table.md) | 80 STA views across four assemblies. Reject both trials on reset removal and retain the original inputs |
| R82 | [Test early ranking on an unrelated design](../../synth-rs/benchmarks/r82/table.md) | FIFO bit rankings scored 0/40 and CTS scored 1/40. The worst setup pins shared one score and peak load with 236 other pins |
| R83 | [Partition compare-select proofs](../../synth-rs/benchmarks/r83/table.md) | Slang proved the tree with 60 word-level SAT searches. All 420 vectors matched and Icarus replayed the failing mutation |

### Early path prediction in R67

At word lowering, identify launch and capture boundaries and clock relationships. Rank arithmetic chains, priority muxes, reductions, high fanout and macro crossings. Retain source spans and stable endpoint identities through transformations. Refine estimates with measured cell costs and realistic loads where available. Label missing models and unknown clocks explicitly. Report setup risks and short-path hold risks independently.

Collect a **new** top-20 distinct endpoint reference per clock group and check type from the R65 inputs. The existing worst-path summaries cannot establish top-20 recall. Compare the same endpoints across stages, show unmatched endpoints, and report overlap divided by the number of reference endpoints. Evaluate a held-out configuration separately from calibration. Track the first warning time as a fraction of total verified synthesis time. Missing evidence keeps a prediction advisory.

### Performance and correctness rules

- Prioritize improvements to single-design wall time. Measure batch speedups separately. Compare against the best equivalent serial implementation on the same host. Report peak RSS, area, slack, proof coverage and wall time together.
- Preserve stable IDs, deterministic reduction order, diagnostics and shared proof budgets. Workers may prepare independent obligations. Do not give every partition a fresh full SAT budget. Preserve counterexample replay, UNKNOWN handling and fail-closed export.
- Scheduling changes should reproduce the same selected netlist and proof outcome. Intentional circuit changes require functional equivalence, differential simulation, and explicit timing and area deltas. Keep reset assumptions and constraints fixed during comparisons.
- GPU work is conditional. Include packing, launches, transfers, synchronization, CPU verification and peak device memory. If one kernel accounts for 10% of the critical path, even removing all its time yields only about 1.11× total speedup. Defer when the measured gain is within noise or the workload is too small.
- Keep correctness regressions in CI. Use a controlled host for performance comparisons. Record new compatibility failures as soon as they surface, including blockers found before R75.

# R71 — Parallel timing trials and register boundaries

**Decision.** Enable incremental screening at fixed rising-edge register
boundaries by default. Keep parallel search opt-in. It helped most on the
falling-edge control where each trial still rebuilds timing. The smaller
adder and the rising-edge control ran faster with one worker.

After loading a timed library and building the AIG, use
`techmap 4 -sdc test.sdc -recover-area -jobs 4 -memory-mib 512`.
The flags apply to this timed mapping command. The existing `synth_auto`
architecture scheduler keeps its inner timing searches serial.

## Results

Wall times in milliseconds are medians of three separate profiled processes
per setting. The [full table](table.md) includes two workers, mapping time,
peak RSS and avoided rebuild counts. [Raw measurements](results.json)
include netlist and endpoint hashes, area, setup slack and search outcomes.

| Design | R70 serial | R71 serial | 4 jobs | 12 jobs | Trial count | Worst slack (ns) | Area (library units) |
|---|---:|---:|---:|---:|---:|---:|---:|
| Registered logic, rising | 466.7 | 335.0 | 343.4 | 340.8 | 14 | 0.608000 | 2815.500 |
| Registered logic, falling | 461.1 | 451.7 | 399.1 | 389.3 | 14 | 0.108000 | 2815.500 |
| Add 32 | 454.2 | 457.1 | 465.4 | 465.1 | 201 | 0.495993 | 206.948 |
| ALU 64 | 1774.8 | 1794.9 | 1735.5 | 1739.6 | 266 | 0.199975 | 1222.004 |
| ALU 128 | 4379.7 | 4336.9 | 4262.4 | 4219.3 | 268 | 0.082211 | 2493.484 |

* Rising-edge screening avoided 13 of 14 rebuilds and gave a 1.39×
  end-to-end speedup over R70 with one worker. For the falling-edge case,
  12 jobs improved R71 wall time by 1.16× over one job and increased
  peak RSS from 39.6 to 75.9 MiB.
* The ALUs improved by about 3% at 12 jobs. The adder regressed by 1.8%.
  The 32-bit adder and ALUs already avoided 163, 235 and 237 rebuilds.
  All three reached search limits. Retain the same limits and avoid
  extrapolating small differences on this host to other designs.
* The register controls use 256 copies of a pair of ANDs feeding XOR and
  a register in the synthetic timed library. The combinational cases use
  the hybrid carry flow and pinned Nangate library. This experiment covers
  setup in the internal STA model. It does not measure Ibex, physical
  timing, or GPU acceleration.

## Correctness and scheduling

The [search](../../crates/passes/src/techmap/timing.rs) enumerates local
alternatives in the existing deterministic order. Workers share an immutable
netlist, timing report and fanout index. Each worker computes an incremental
prediction or rebuilds timing for an unsupported trial. The owner compares
results against the latest incumbent in enumeration order. Every potential
winner requires full STA and the same limit checks. Only one local edit
advances the snapshot. Discard all other scores, including edits sharing
a gate or load with that winner. Existing grouped recovery and phase changes
remain serial with full timing on the combined proposal.

The [scheduler](../../crates/passes/src/budget.rs) reserves 8 MiB for the
worker stack plus 1 MiB per 256 bits and instances combined, rounded up.
The default job count is one. With multiple jobs the default memory estimate
uses R68 host and cgroup headroom. Low headroom falls back to inline work.
Reservations approximate additional memory. They cannot enforce peak RSS.

The [scorer](../../crates/techlib/src/sta/incremental.rs) stops at register
data inputs and preserves fixed launch times. Changed loads on a launch or
a setup check, falling launches, rotations and incomplete timing require a
full analysis. [Feedback tests](../../crates/techlib/tests/graph.rs) cover
changed launch and setup loads. The [shared fanout regression](../../crates/techlib/tests/nldm.rs)
shows a previously out-of-range sibling becomes legal after a smaller
load is committed. Reusing the previous prediction would miss that edit.

All 763 trials across the five audit runs received full timing analysis.
The 726 incremental predictions had to agree exactly on area and the entire
sorted endpoint records, or match the full error code. Audit mode disables
early rejection. The runner compared 1,248 reported endpoint paths across
the five designs at CLI precision, all proof and search output except
screening counters, and the byte hashes of emitted netlists. All matched
the saved pre-R71 executable for every job count and audit run. All cases
passed the active mapped equivalence check. Earlier SAT and export gates
remain enabled.

## Reproduce

Base revision `52c07b84` plus the R66–R71 workspace changes. Ryzen 9 3900X,
12 physical cores, 24 logical CPUs, WSL2, 15.6 GiB RAM, Rust 1.101.0 and
slang v9.1. The [runner](measure.py) uses GNU time for RSS and includes
startup, profiling, complete timing reports, proof and export in wall time.
It reverses the order of settings on the second repetition. Audit runs use
four jobs and are excluded from the medians. Both executable hashes appear
in the archive. After a lint-only change to the missing-model check,
the final release executable
`5974b3efd56dfdd4d8524e59a5032a4612a9d3d7ad0c40655aea5abbe698a5cf`
repeated serial and four-job full-audit checks on all five designs.
Its comparisons matched the archive. Use the [P0 library](../QOR.md#reproduce) and a fresh
directory. Omit `--previous` to compare R71 settings alone.

```sh
export SLANG_PREFIX="$PWD/build/install"
cargo build --locked --release -p synth-rs-cli --features slang
python3 -B benchmarks/r71/check.py
python3 -B benchmarks/r71/measure.py /path/to/Nangate.lib build/r71-run --previous /path/to/pre-R71
python3 -B benchmarks/r71/report.py build/r71-run/results.json
python3 -B benchmarks/r71/report.py benchmarks/r71/results.json | diff -u benchmarks/r71/table.md -
```

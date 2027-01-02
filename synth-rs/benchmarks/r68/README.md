# R68 · Bounded CPU and memory scheduling

**Decision.** Allow up to four concurrent trials for these arithmetic
designs when memory permits. A larger job limit produced no additional
parallel work. With limited headroom use two reservations or force
`-jobs 1`. The numbers below compare worker counts within R68. R66
already ran candidates concurrently, so these ratios do not measure a
speedup over the previous scheduler.

## Measurements

Medians for one verified compile on the Ryzen 9 3900X, 12 physical cores
and 24 logical CPUs under WSL2. The release binary used the R65 Git base
`52c07b8` plus the R66–R68 workspace changes. See the [build manifest](host.json)
for hashes. Each jobs column gives wall seconds. Speedup is the median of
five within-round serial to four-job ratios.

| P5 case | 1 job | 2 jobs | 4 jobs | 12 jobs | Speedup | Peak MiB, 1 → 4 | CPU seconds, 1 → 4 |
|---|---:|---:|---:|---:|---:|---:|---:|
| Add 32 | 0.916 | 0.790 | 0.492 | 0.489 | 1.86× | 33.7 → 50.8 | 0.91 → 0.95 |
| ALU 32 | 2.576 | 1.840 | 1.126 | 1.123 | 2.28× | 41.8 → 87.5 | 2.57 → 2.73 |
| Add 128 | 2.805 | 2.376 | 1.389 | 1.391 | 2.02× | 50.9 → 99.4 | 2.80 → 2.90 |
| ALU 128 | 13.318 | 9.083 | 5.527 | 5.566 | 2.40× | 82.4 → 234.8 | 13.31 → 14.06 |

Both adders have three independent candidates. At two jobs the third runs
alone after the first pair finishes, which limits speedup. Both ALUs have
four candidates. On ALU 128 with four jobs the coordinator waited 4.58 s
in joins, and early workers finished a combined 4.32 worker-seconds before
the last one. A twelve-job request still runs just four trials. The small
differences between four and twelve requests are within run variation.

| Four-job pressure probe | Reservation per trial | Serial fallback peak | Two-slot peak | Two-slot wall |
|---|---:|---:|---:|---:|
| Add 32 | 42 MiB | 33.5 MiB | 48.2 MiB | 0.83 s |
| ALU 32 | 54 MiB | 42.4 MiB | 62.9 MiB | 2.03 s |
| Add 128 | 66 MiB | 50.5 MiB | 88.3 MiB | 2.39 s |
| ALU 128 | 114 MiB | 83.5 MiB | 150.1 MiB | 9.10 s |

All 184 launches matched the corresponding R66 stdout and mapped Verilog
hashes. The [offline audit](report.py) checks input digests, scripts, admission,
candidate verification counts and stable proof counters. These are the
same circuits independently qualified in [R66](../r66/README.md), with the
same area and timing under those constraints. R68 did not repeat external
simulation or STA. The release [smoke test](check.py) also injects a bad SDC
and checks identical first errors and blocked export. Rust tests cover
ties, M10 replay order, nested work, cancellation, multiple panics and reuse.

## Using the budget

```sh
target/release/synth-rs --trace -p 'read_liberty examples/techlib/educational.lib; read_verilog examples/and_gate.sv; synth_auto -jobs 4 -memory-mib 256; equiv'
```

The example above has only one candidate. Use `-adder auto` on a wide
add/subtract design to exercise the parallel path. An SDC already selects
automatic adder evaluation by default. The independent candidates are ripple,
prefix, hybrid and, when applicable, a shared datapath. This change covers
`synth_auto`. The explicit Ibex mapping and proof commands remain serial.

* Each selection owns one [budget](../../crates/passes/src/budget.rs). Positive
  `-jobs N` limits active candidate computations. The default is Rust's
  available parallelism, falling back to one. A coordinating caller waits
  during parallel evaluation. A final singleton runs on the caller.
* Positive `-memory-mib N` specifies the estimated workspace available to
  the current trials. Without an explicit value, use half of available
  memory at command entry, rounded down to MiB. Linux checks MemAvailable
  and remaining capacity under each visible cgroup v2 memory limit.
  Without a readable memory estimate only the CPU limit applies.
* The [reservation](../../crates/cli/src/auto.rs) is 32 MiB plus one MiB
  per 16 word signal bits and one MiB per MiB of source, rounding both
  terms up. This heuristic uses the R66 arithmetic workloads as a starting
  point. A group admits the smaller of the CPU limit and the number of
  whole reservations that fit, bounded by the candidate count. At least
  one trial always runs, even when the allowance is smaller.
* **This is a scheduling estimate.** It does not enforce a hard limit on
  process RSS. The base design, retained winner or retry, libraries and
  allocator state also occupy memory. Complex cut searches or proof work
  can exceed an estimate. There is no recovery guarantee for OS memory
  exhaustion. Reset lowering is serial to preserve diagnostics.
* Stages borrow the budget exclusively. Nested calls inherit one lane and
  run inline. The next group starts after the current group has joined and
  its results have been consumed. Rejected trials then release their memory.
  `--trace` reports `budget.slots` and `budget.trial_mib` in the size field
  alongside R66 worker, batch and join records.

## Failure and correctness contract

Results and M10 query traces are consumed in original candidate order.
The existing eligibility, retry, proof budgets, equivalence rechecks and
strict score comparison remain in place. A tie retains the first candidate.
On a worker error, the lowest failed index cancels later indices cooperatively
before work starts and between passes. Earlier candidates can still establish
the first serial error. This does not interrupt an in-progress pass or SAT
search. Every spawned worker is joined, including on spawn failure or
unwinding panic. A failed command never publishes a partial winning design.
The CLI stops before subsequent export. Process aborts bypass the scheduler.

## Reproduction

From the Cargo workspace on Linux use the [R66 environment](../r66/README.md)
and the same SHA-256 checked Nangate library. Use a fresh output directory.

```sh
export SLANG_PREFIX="$PWD/build/install"
cargo build --locked --release -p synth-rs-cli --features slang
python3 -B benchmarks/r68/check.py
python3 -B benchmarks/r68/measure_budget.py --lib /path/to/Nangate.lib --out build/r68
python3 -B benchmarks/r68/report.py build/r68 > build/r68/reference.json
```

Replay the archived evidence offline with Python 3.10 or later.

```sh
python3 -B benchmarks/r68/report.py benchmarks/r68 | diff -u benchmarks/r68/reference.json -
```

[Host](host.json) records CPU topology, affinity, binary and source hashes,
tool versions and limits. Count distinct socket and physical core pairs
visible through process affinity. Run one process at a time. Each job count
gets one plain warm-up and five pairs of plain and traced launches. Reverse
order on even rounds. Two further traced launches per design exercise a
one MiB allowance and exactly two reservations. These probes are correctness
checks, excluded from speedup comparisons.

[Summary](reference.json) values are minimum, median and maximum.
Wall, CPU, peak RSS and paired speedup come from plain launches. CPU is
user plus system time. Traced runs supply the sum of caller join durations
and the sum of each worker's finish gap to the last worker in its group.
The gap measures imbalance in worker-seconds. Both measures overlap
execution and must not be added to wall time. Singletons have no worker
wait. Raw traces, scripts, hashes, warm-ups and process counters are retained
for [add 32](add-32.json.gz), [ALU 32](alu-32.json.gz),
[add 128](add-128.json.gz) and [ALU 128](alu-128.json.gz).

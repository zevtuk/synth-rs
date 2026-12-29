# P3 incremental timing and search

[Paired measurements](incremental-reference.json) on the eight P2 hybrid
carry designs show a **3.10× median speedup in techmap** and **2.31× in
the complete command sequence**. All eight emitted netlists remained
byte-identical to the verified [P2 results](carry-reference.json).
The timings measure synthesis runtime. Circuit area and delay were unchanged.

## What changed

P2 cloned the complete design and rebuilt timing for every local edit.
For example, a 256-bit ALU searched 256 alternatives and committed three
changes. The mapper can rule out many edits using only the information
that determines their ranking, namely area and the ordered endpoint slacks.

The [scorer](../crates/techlib/src/sta/incremental.rs) indexes the current
accepted graph once per search round. It recomputes affected physical
loads, then propagates changed arrivals and slews in topological order.
A capacitance change can affect a sibling path even when that path
bypasses the edited gate. Propagation stops at unchanged signals.
The design and baseline graph stay immutable during screening.

The [search](../crates/passes/src/techmap/timing.rs) applies the existing
timing or area recovery comparison before cloning the design. It fully
analyzes potential improvements, checks limits and retains the original
proofs. Sequential designs, rotations and unsupported edits still use
full analysis. The 128-trial budget per phase stays unchanged.

## Results

Times are milliseconds, rounded after taking the median of two runs
per version. Speedups use unrounded measurements.

| Case | P2 techmap | P3 techmap | Speedup | P2 all commands | P3 all commands | Rebuilds avoided |
|---|---:|---:|---:|---:|---:|---:|
| Add 32 | 1219 | 347 | 3.51× | 1408 | 517 | 163/200 |
| Add 64 | 2125 | 678 | 3.13× | 2468 | 1005 | 215/256 |
| Add 128 | 3543 | 826 | 4.29× | 4387 | 1673 | 244/256 |
| Add 256 | 5898 | 1920 | 3.07× | 8711 | 4739 | 238/256 |
| ALU 32 | 2494 | 820 | 3.04× | 2942 | 1267 | 214/256 |
| ALU 64 | 4363 | 1349 | 3.23× | 5524 | 2405 | 235/256 |
| ALU 128 | 8120 | 3305 | 2.46× | 11231 | 6235 | 237/256 |
| ALU 256 | 19108 | 10291 | 1.86× | 29150 | 20883 | 240/256 |

Screening avoided 1,786 of 1,992 trial rebuilds (89.7%). An additional
audit run per design compared all 1,992 predictions to full analysis,
including 88 unavailable timing results. Successful predictions had to
match area and the complete sorted endpoint records exactly. Failed
lookups had to agree on the error code. Trial counts, unavailable counts,
accepted changes, truncation flags and netlist hashes matched P2.

A fresh run of the [40-case carry comparison](CARRY.md#verification-and-reproduction)
matched every P2 row field except runtime and memory. All 38 emitted
netlists passed simulation and ABC equivalence. The two automatic
256-bit cases still rejected the 1 ns deadline.

These measurements use three concurrent workers on a shared machine.
Other tests ran during part of the experiment. The aggregate speedup is
the median of per-design ratios. The complete sequence uses the sum of
CLI command timers, including internal proofs and Verilog emission.
It excludes process startup and external validation. The results cover
fixed hybrid carry mapping on one library. All eight searches still
reported truncation. Raising the budget would need a separate experiment.

## Reproduce

Build the baseline CLI from commit `b8a10ce` in a separate checkout,
then run from the P3 Rust workspace at commit `76dca1c` with the [P0 library](QOR.md#reproduce)
and a fresh output directory.

```sh
cargo build --release --locked -p synth-rs-cli
python3 -B benchmarks/incremental.py /path/to/p2/synth-rs /path/to/Nangate.lib build/incremental --jobs 3
python3 -B -m unittest discover -s benchmarks
```

The [runner](incremental.py) alternates baseline and incremental order,
then runs the new binary with `SYNTH_RS_CHECK_INCREMENTAL=1`. That last
run forces a full rebuild even for rejected trials and is excluded from
the runtime comparison. The default is one worker.

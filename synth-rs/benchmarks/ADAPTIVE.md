# P4 adaptive timing search

The [40-run comparison](adaptive-reference.json) repeats the [P2 carry
suite](CARRY.md) with the same Nangate library, 50 ps input slew, 5 fF
loads and 1 ns period. The P3 replay had matched P2. Automatic area
selection now meets setup on eight of eight designs, up from six. All
40 emitted netlists passed simulation and independent ABC equivalence.
All 30 rows at widths 32 through 128 retained identical netlist hashes.

| Automatic mapping | P3 best candidate, ns | P4 OpenSTA, ns | Slack, ps | P4 area | Timing trials on winning cover |
|---|---:|---:|---:|---:|---:|
| Add 256 | 1.044263 | 0.988324 | 11.676 | 1939.938 | 512 |
| ALU 256 | 1.143902 | 0.999746 | 0.254 | 5292.070 | 896 |

P3 rejected both mappings. Its column shows the fastest observed candidate
before rejection. P4 chose hybrid carry for both. Compared with the P3
fixed hybrid covers, area rose 0.055% for the adder and 2.10% for the ALU.
The ALU margin is very small. These pre-layout measurements exclude wire
parasitics and do not establish post-layout closure.

Across the eight verified automatic results, median paired area was
1.044× Yosys/ABC and critical delay was 0.297×. Automatic synthesis took
12.0× as long in this six-worker run. These comparisons include multiple
architectures and internal proofs. They apply only to the measured suite.
The 256-bit automatic ALU took 69.3 seconds versus 52.4 seconds in the
P3 run that rejected it. Concurrent test activity makes runtime approximate.

## Why change the search order and cut size?

The 256-bit prefix adder's critical path contained three OR4_X1 stages
with delays of 120, 121 and 118 ps. Searching from the endpoint could
exhaust the first 128 trials before reaching them. The table records
pilot native arrivals in ns for fixed architectures after area recovery.
The extended pilots allowed up to eight 128-trial batches while setup
was violated. The ranked pilots started ordering gates by descending
critical-path arc delay after batch one. These pilots tested a wider
range of budgets than the default policy.

| 256-bit design | Original k=4 | More batches k=4 | Ranked k=4 | Original k=3 | Ranked k=3 |
|---|---:|---:|---:|---:|---:|
| Add prefix | 1.044263 | 0.984924 | 0.971586 | 0.971338 | — |
| Add hybrid | 1.059657 | 1.025462 | 0.983815 | 0.911624 | — |
| ALU prefix | 1.155421 | 1.098868 | 1.060796 | 1.047465 | 0.997806 |
| ALU hybrid | 1.143902 | 1.125068 | 1.090375 | 1.024036 | 0.999746 |

Both k=4 adders closed within 512 ranked trials. Neither k=4 ALU
closed even with 1,024. Reducing the maximum cut from four leaves to
three moved the hybrid ALU within 24 ps, then ranked search closed it
in 896 timing trials. That motivates a bounded retry on the closest
carry candidate. The 10% extension and 20% retry thresholds are
heuristics drawn from these misses. They need evaluation on other
libraries and designs. There is no special case for a particular width.

In a separate [32-bit population count test](../crates/cli/tests/pipeline.rs)
with the synthetic timed library, the 3 ns csa31/prefix candidate
moved from −72 ps to +4 ps slack. The area objective then selected it
at area 332.5, down from 391.5 for balanced ripple. The 2 ns case
still fails without publishing a netlist.

## Reproduction

Use the [P0 prerequisites](QOR.md#reproduce) and a fresh directory.

```sh
cargo build --release --locked -p synth-rs-cli
python3 -B benchmarks/qor.py /path/to/Nangate.lib build/adaptive --sta /path/to/sta --jobs 6 --carry
python3 -B -m unittest discover -s benchmarks
```

The archive includes all measured four-input candidates, the three-input
retry, trial counts by phase, and external validation. Explicit
`techmap 4 -sdc` keeps the requested cut bound. Only `synth_auto` can
retry with three leaves. The two fixed four-input ALUs at 256 bits
still miss setup. The selector's area objective stops timing repair at
closure, so its emitted adder can differ from the fixed hybrid run.

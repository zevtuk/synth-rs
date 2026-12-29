# P2 carry architecture selection

The [40-run comparison](carry-reference.json) covers four unsigned
wrapping adders and four ALUs with addition, subtraction, AND and XOR.
All eight ripple netlists match the [P1 archive](load-repair-reference.json)
byte for byte. Each fixed prefix and hybrid netlist also matched its
pilot run. All 38 emitted netlists passed simulation and independent
ABC equivalence against RTL. Native critical arrival agreed with
OpenSTA within 0.017 ps.

## OpenSTA arrival in ns

| Design | Ripple | Prefix | Hybrid | Yosys/ABC | Automatic area selection |
|---|---:|---:|---:|---:|---:|
| Add 32 | 1.967 | 0.526 | 0.551 | 1.132 | 0.561 |
| Add 64 | 3.944 | 0.688 | 0.671 | 1.955 | 0.709 |
| Add 128 | 7.897 | 0.809 | 0.851 | 3.242 | 0.856 |
| Add 256 | 15.804 | 1.044 | 1.060 | 4.178 | Infeasible |
| ALU 32 | 2.116 | 0.640 | 0.690 | 1.328 | 0.690 |
| ALU 64 | 4.304 | 0.814 | 0.789 | 2.504 | 0.825 |
| ALU 128 | 8.633 | 0.961 | 0.966 | 4.614 | 0.969 |
| ALU 256 | 17.119 | 1.155 | 1.144 | 8.764 | Infeasible |

Both new architectures met 1 ns on six designs. Ripple and the tested
Yosys/ABC flow met none. Hybrid cost less area than prefix on all eight,
while prefix had the shortest delay on five. Retaining both lets the
selector respond to the requested objective. Automatic area selection
chose hybrid on all six feasible designs. It stops timing improvement at
closure before recovering area. The fixed flows keep searching for slack
before recovery. This accounts for differences between the two columns.

## Median paired ratios

| Comparison | Pairs | Area | Delay | Area × delay | Wall time |
|---|---:|---:|---:|---:|---:|
| Prefix / ripple | 8 | 1.368 | 0.143 | 0.202 | 2.17 |
| Hybrid / ripple | 8 | 1.323 | 0.141 | 0.196 | 2.10 |
| Hybrid / ABC | 8 | 1.043 | 0.289 | 0.286 | 10.64 |
| Auto / ripple | 6 | 1.310 | 0.186 | 0.250 | 3.67 |
| Auto / ABC | 6 | 1.038 | 0.346 | 0.354 | 15.00 |

These measurements cover a small arithmetic suite and one library.
The six-worker run included other concurrent tests. Timing ratios for
synthesis wall time are indicative. Native synthesis includes SAT checks
and auto evaluates multiple complete mappings. The fixed flows reported
truncated timing search on every native design. The two deadline misses
show what these candidates achieved within the search budget. They do
not establish a physical lower bound.

## Verification and reproduction

The first experiment exhausted the default word-level SAT limits on 14
of 16 prefix and hybrid trials when checked against a serial carry chain.
The [symbolic reference](../crates/passes/src/equiv/word.rs) now folds
adjacent intervals using a stack. The [lowerer](../crates/passes/src/bitblast/arithmetic.rs)
recursively distributes carries. Both use the identity that a group
generates carry or propagates its incoming carry. The proof still checks
all word bits and state boundaries with unchanged limits. Independent
ABC checks start from the original RTL. Primitive simulation additionally
checks wrapping sums and differences against integer arithmetic, including
odd widths, partial blocks and long carry chains.

Use the [P0 prerequisites and measurement setup](QOR.md#reproduce).

```sh
cargo build --release --locked -p synth-rs-cli
python3 -B benchmarks/qor.py /path/to/Nangate.lib build/carry --sta /path/to/sta --jobs 6 --carry
```

The runner allows 60 seconds per fixed synthesis and 180 seconds for
automatic selection. It records all candidates and exits nonzero for
incomplete coverage, including the two expected 256-bit rejections.
Use `python3 -B -m unittest discover -s benchmarks` for offline checks.

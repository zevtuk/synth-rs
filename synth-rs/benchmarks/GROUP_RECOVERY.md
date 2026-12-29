# P6 grouped area recovery

[Full results](group-recovery-reference.json) cover the same 40 carry runs
as [P4](ADAPTIVE.md). [P5](RUNTIME.md) preserved those mappings. All 40
P6 netlists passed simulation and independent ABC equivalence. Of 32 native
runs, 19 used less area and 13 tied. No previously passing design missed
the 1 ns setup target. All eight automatic mappings closed in native STA
and OpenSTA with the original 50 ps input transition and 5 fF load.

## Why group edits?

Seven of eight selected P5 mappings used all 128 single-edit recovery
trials. The mapper ranked many alternatives before committing one change
and starting a fresh scan. A pilot increased only the recovery budget to
512. On the 128-bit ALU this reduced area by 1.596 units (0.063%).
Trying independent substitutions together recovered 30.324 units on
the same design. Each group uses one full timing analysis. Disjoint gates
can still share upstream loads and downstream paths, so the joint check
is essential.

The table uses the area of the selected architecture. The two pilot
columns use the native library area, rounded to three decimals. The P5
and P6 columns use Yosys area on emitted netlists. The final column
counts P6 full group trials on the selected cover, including rejections.

| Design | P5 | 512 single trials | Group, 3 splits | P6, 5 splits | Group trials |
|---|---:|---:|---:|---:|---:|
| Add 32 | 210.140 | 210.140 | 210.140 | 210.140 | 0 |
| Add 64 | 456.190 | 451.934 | 451.934 | 451.934 | 1 |
| Add 128 | 949.088 | 944.832 | 934.724 | 934.724 | 1 |
| Add 256 | 1939.938 | 1938.874 | 1910.146 | 1908.018 | 11 |
| ALU 32 | 586.264 | 583.604 | 583.604 | 583.604 | 5 |
| ALU 64 | 1241.954 | 1237.698 | 1229.718 | 1228.654 | 9 |
| ALU 128 | 2535.778 | 2534.182 | 2508.646 | 2505.454 | 11 |
| ALU 256 | 5292.070 | 5290.740 | 5240.998 | 5228.230 | 19 |

Five levels of splitting improved four cases over three levels and tied
the rest. P6 keeps the original 128 single-edit trials, then tries up to
128 nonoverlapping edits on a timing-clean truncated cover. Five levels
cap extra work at 63 full analyses in the worst case. This is a heuristic
chosen on this suite. It can miss good edits when a group still contains
a timing violation at the split limit. A [synthetic test](../crates/passes/src/techmap/timing/group.rs)
exercises this limit, failed-group rollback, depth constraints and partial
recovery with a tight output. Existing mapped equivalence proofs still
run on the resulting cover.

## Tradeoffs

Median paired area fell 1.13% across the eight automatic runs. Median
area relative to Yosys/ABC fell from 1.0436× to 1.0289×. The four ALUs
remain larger than ABC. ABC missed the 1 ns target on all eight cases.
These ratios describe this library, flow and workload.

Recovery can spend slack. OpenSTA delay for the automatic 64-bit ALU
rose by 0.111 ps. The 128-bit ALU improved by 2.935 ps and the other six
automatic delays were unchanged. Four fixed architectures also spent
slack, by up to 38.12 ps. The 256-bit automatic ALU retained just 0.254 ps
of slack before routing. These measurements exclude wire parasitics.

The harness ran the eight automatic designs once per version, one command
at a time with three candidate workers, alternating which version ran
first. Median paired wall time was 0.981× P5 and median peak RSS was
1.001×. Wall-time ratios ranged from 0.81× to 1.08×. Other tests ran
on the same host. These measurements do not establish a speedup.

## Reproduce

Use the [QoR prerequisites](QOR.md#reproduce) and the release binary
from P5 commit `5d27cea`. Use fresh output directories. The paired harness
checks both binary digests and replays each mapping against its archived
netlist hash and proof count.

```sh
cargo build --release --locked -p synth-rs-cli
python3 -B benchmarks/qor.py /path/to/Nangate.lib build/p6carry --sta /path/to/sta --jobs 4 --carry
python3 -B benchmarks/recovery.py /path/to/p5-synth-rs build/p6carry build/p6paired
python3 -B -m unittest discover -s benchmarks
```

For the larger single-edit pilot, build P5 with the initial budget in
`Search::phase` set to `if recover { 4 * BATCH } else { BATCH }`. For
the three-split pilot, set `MAX_SPLITS` to 3 on P6. Use the same automatic
flow from `qor.carry_flows()` and read the selected area for each fixture.

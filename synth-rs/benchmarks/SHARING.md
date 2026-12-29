# P7 shared addition and subtraction

The [40-run archive](sharing-reference.json) repeats [P6](GROUP_RECOVERY.md)
on the same Nangate library at a 1 ns period, 50 ps input transition and
5 fF output load. The four automatic ALUs selected the new candidate.
The original ripple, prefix and hybrid scores were unchanged. The other
36 emitted netlists retained their P6 hashes. All 40 passed Icarus
simulation and independent ABC equivalence.

| ALU | P6 area | P7 area | Reduction | Cells before → after | OpenSTA delay (ns) |
|---|---:|---:|---:|---:|---:|
| 32 | 583.604 | 454.328 | 22.15% | 532 → 370 | 0.614051 |
| 64 | 1228.654 | 936.320 | 23.79% | 1130 → 769 | 0.749211 |
| 128 | 2505.454 | 1906.156 | 23.92% | 2406 → 1568 | 0.886865 |
| 256 | 5228.230 | 3851.414 | 26.33% | 4849 → 3168 | 0.999585 |

Across the eight automatic adders and ALUs, median paired area changed
from 1.0289× to 0.8887× the Yosys/ABC flow. P7 used less area and had
lower critical delay in all eight pairs. All automatic results met setup.
The ABC baseline missed the deadline on all eight. The 256-bit ALU has
only 0.415 ps pre-layout margin, and these runs model no wire parasitics.
The fixtures share a narrow set of arithmetic patterns. Results do not
establish an advantage on general RTL.

## Why share a prefix adder?

In the ALU the two arithmetic outputs feed only a mux. With subtraction
selected by `m`, the mux of two arithmetic operations can be factored
into `a + (b XOR {W{m}}) + m`. The low bit simplifies to `a[0] XOR b[0]`
and its carry to `b[0] ? a[0] : m`. This replaces a second carry network
and a bank of output muxes with conditional operand logic.

Moving selection before carry propagation makes timing sensitive to cut
size. The fixed-flow pilot used explicit timed techmap with area recovery.
On the 256-bit ALU, a shared hybrid with four-leaf cuts missed by 195.552 ps.
A shared prefix with four-leaf cuts missed by 153.970 ps. Three-leaf prefix
cuts met setup by 1.436 ps. At 128 bits this last choice increased native
area from 1893.654 to 1906.156 versus four-leaf prefix cuts, and increased
slack from 14.038 to 128.904 ps. Automatic selection therefore evaluates
one three-leaf shared prefix candidate alongside the original choices.
The automatic area objective stops timing repair at closure, which can
produce different slack from the fixed pilot.

The initial unsplit proof exhausted the four-million learned-literal
budget. The [word proof](../crates/passes/README.md) now checks both
values of the selector source against the original two-operation reference.
Each branch receives simulation-guided decisions under that value.
The second branch receives only the remaining budget. The solver must
prove both full disagreement formulas unsatisfiable. Directed tests
check witness replay for either polarity and exhaustion across branches.

## Runtime and memory

A separate replay ran one synthesis invocation at a time with `-jobs 4`,
alternating P6 and P7 order across widths. Each version ran once per ALU
on a shared machine. Median paired wall time rose 5.0% and peak RSS rose
23.2%. The 256-bit case avoided P6's three-input retry, taking 17.29 s
versus 27.52 s. P7 peak RSS there was 424 MiB. The 64- and 128-bit runs
took longer. Use `-jobs 1` to limit concurrency. In the four-worker carry
suite P7 automatic synthesis took 4.53× the Yosys/ABC time at the median.

## Reproduce

Use the [QoR prerequisites](QOR.md#reproduce), a P6 release executable
from `14aafde`, and fresh output directories.

```sh
cargo build --release --locked -p synth-rs-cli
python3 -B benchmarks/qor.py /path/to/Nangate.lib build/p7carry --sta /path/to/sta --jobs 4 --carry
python3 -B benchmarks/sharing.py /path/to/p6-synth-rs build/p7carry build/p7paired
python3 -B -m unittest discover -s benchmarks
```

For the fixed shared-prefix comparison, substitute `bitblast -adder shared`
in the prefix script from `qor.carry_flows()` and run with `techmap 4`
and `techmap 3`. The hybrid pilot was experimental and is not a CLI mode
for shared arithmetic.

# P8 Liberty-based polarity rewriting

The [paired archive](phase-reference.json) repeats [P7](SHARING.md) with
the same Nangate library, 1 ns clock, 50 ps input transition and 5 fF
loads. All 40 mapped netlists passed simulation and independent ABC
equivalence. Of the 32 native runs, 21 used less area and 11 tied.
All eight automatic selections retained their architecture, reduced area
and improved OpenSTA delay. Median paired reductions were 1.22% in area
and 4.53% in delay.

| Automatic design | P7 area | P8 area | Inverters P7 → P8 | P7 delay (ns) | P8 delay (ns) |
|---|---:|---:|---:|---:|---:|
| Add 32 | 210.140 | 206.948 | 32 → 26 | 0.561002 | 0.511676 |
| Add 64 | 451.934 | 447.412 | 84 → 76 | 0.709273 | 0.680077 |
| Add 128 | 934.724 | 928.872 | 152 → 142 | 0.855964 | 0.807002 |
| Add 256 | 1908.018 | 1898.442 | 354 → 339 | 0.988324 | 0.973453 |
| ALU 32 | 454.328 | 449.008 | 37 → 29 | 0.614051 | 0.583658 |
| ALU 64 | 936.320 | 924.350 | 83 → 65 | 0.749211 | 0.684988 |
| ALU 128 | 1906.156 | 1879.556 | 177 → 137 | 0.886865 | 0.865512 |
| ALU 256 | 3851.414 | 3796.884 | 366 → 284 | 0.999585 | 0.971605 |

The 256-bit ALU gained 27.98 ps of setup margin. Its remaining 28.40 ps
is a pre-layout estimate with no wire parasitics. The fixed 32-bit prefix
ALU traded 29.91 ps of delay for 3.458 area units, still meeting setup.
No fixed configuration lost closure.

## Why change polarity across gates?

Of 152 inverters in the P7 128-bit adder, 78 were driven by an OAI21
and fed an OAI21 and an XOR2. A single-cell substitution cannot change
the shared signal's meaning without affecting both consumers.
For example, inverting the output of an OAI21 yields
`A & (B1 | B2)`. An AOI21 driven by `!A`, `!B1` and `!B2` implements
the same function by De Morgan's law. Both cells cost 1.064 area units
in this library, and removing an INV_X1 saves 0.532. Complementing a
NAND2_X1 by substituting AND2_X1 costs 0.266. The mapper includes
such costs and the cost of changing other consumers in each decision.
It matches functions from the loaded Liberty file independently of names.

A pilot that also tried removing shared input inverters tied on all
four ALUs and cost 0.266 more on each adder than bypassing those
inverters while leaving their other loads intact. Scanning backward
then saved another 1.064 on the 256-bit adder and tied on the other
seven area results. Reverse order also improved the 256-bit ALU's
setup margin from 18.77 to 28.40 ps compared to the forward pilot.
These are greedy choices measured on this suite.

The [implementation and tests](../crates/passes/src/techmap/timing/phase.rs)
cover side loads, missing functions, public outputs, area increases and
timing failures. Each winning design accepted its disjoint rewrites
in one additional full timing analysis. The original cover and mapped
equivalence checks remain mandatory.

## Costs and scope

The paired replay ran each automatic design once per version with
four candidate workers. It alternated version order across fixtures and
verified both netlist hashes and proof counts. Median wall-time change
was +3.7% and median peak RSS change was +1.3%. Other tests ran on this
host, so these single pairs give only approximate resource costs.

Relative to the Yosys/ABC flow, median paired area was 0.876× and delay
was 0.261× on these eight automatic designs. Synthesis took 4.86× as
long in the four-worker carry run. The results apply to this arithmetic
suite and library.

## Reproduce

Use the [QoR prerequisites](QOR.md#reproduce) and a P7 release binary
from `aaa0407`. The harness verifies the library and executable hashes.
Use fresh output directories.

```sh
cargo build --release --locked -p synth-rs-cli
python3 -B benchmarks/qor.py /path/to/Nangate.lib build/p8carry --sta /path/to/sta --jobs 4 --carry
python3 -B benchmarks/phase.py /path/to/p7-synth-rs build/p8carry build/p8paired
python3 -B -m unittest discover -s benchmarks
```

For inverter counts, sum the `INV_*` entries of `num_cells_by_type`
in the corresponding P7 and P8 auto directories' `stats.json` files.

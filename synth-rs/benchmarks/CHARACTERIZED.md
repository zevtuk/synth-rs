# Timing and reduction selection

The native selector applies SDC constraints to all three candidates
before ranking. The [integration test](../crates/cli/tests/pipeline.rs)
uses the synthetic timed library with a 32-bit population count, an
explicit clock port, 0.05 ns input and output delays and 0.02 pF load.
At a 4 ns period the minimum-area winner is csa31. Tightening the
period to 3 ns selects balanced. At 2 ns no candidate meets timing and
the script stops before emission. Unconstrained designs are rejected.

## Characterized experiment

The [external runner](characterized.py) uses the same P3 graphs with a
different mapper and timing engine. It checks each graph against the
[P3 reference](reductions-reference.json), maps with ABC `map -a`,
expands the gates through Yosys using the Liberty functions, and requires
ABC combinational equivalence against the graph. OpenSTA then times those
gates. The original P3 experiment checks source equivalence separately.

To reproduce from the Cargo workspace, supply the NangateOpenCellLibrary
Liberty file matching the SHA-256 in the [report](characterized-reference.json)
and a path to OpenSTA. Neither external dependency is bundled. The P3
directory must contain the original graph exports.

```sh
python3 -B benchmarks/reductions.py build/reductions
python3 -B benchmarks/characterized.py build/reductions "$NANGATE_LIB" build/sta --sta "$STA" --period-ns 1.3
```

A 2 ns exploratory run showed that all three 256-bit designs met setup.
A second run used 1.3 ns to separate the two smaller implementations.
Both used a virtual clock, zero external delays, 0.05 ns input transition,
5 fF output load and no routed parasitics. Area comes from ABC's library
mapping report. Delay is the period minus reported worst setup slack.

| Width | Balanced delay (ns) | CSA31 delay (ns) | CSA63 delay (ns) | Lowest area meeting 1.3 ns |
|---:|---:|---:|---:|---|
| 32 | 0.591 | 0.730 | 0.710 | CSA63 |
| 64 | 0.757 | 0.900 | 1.042 | CSA63 |
| 128 | 0.932 | 1.084 | 1.206 | CSA63 |
| 256 | 1.102 | 1.287 | 1.417 | CSA31 |

At 256 bits CSA31 uses 1,390.47 area units versus 1,598.61 for balanced.
It saves 13.0% but retains only 12.84 ps of setup margin. CSA63 uses
1,371.33 units and misses setup by 117.415 ps. The ranking is sensitive
to the period, load, mapping recipe and library corner. These pre-layout
results cannot predict routed timing or signoff. The native Liberty
parser still supports only its documented subset.

# P0 combinational synthesis comparison

The [reference run](qor-reference.json) compares synth-rs at `a8f9d0d`
with Yosys/ABC on 27 designs. Native timing mapping produced 17 independently
verified results. Yosys/ABC produced 27. **Coverage is the first gap to close.**
The paired results below cannot establish a winner across the full suite.

| Flow | Verified | Synthesis errors | External proof timeouts | Verified within 1 ns |
|---|---:|---:|---:|---:|
| Native timing with area recovery | 17 | 8 | 2 | 9 |
| Native area only | 23 | 0 | 4 | 11 |
| Yosys/ABC | 27 | 0 | 0 | 12 |

Each entry below is the median of per-design ratios on the verified
intersection. Smaller is better. Deadline counts follow the same order
as the two flows in each row.

| Comparison | Pairs | Area | Delay | Area × delay | Wall time | Peak RSS | Met 1 ns |
|---|---:|---:|---:|---:|---:|---:|---:|
| Native timing / ABC | 17 | 0.953 | 0.847 | 0.836 | 4.65 | 1.00 | 9 / 10 |
| Native area / ABC | 23 | 0.944 | 1.085 | 1.016 | 1.27 | 1.06 | 11 / 12 |
| Native timing / native area | 17 | 1.000 | 0.999 | 1.000 | 3.85 | 1.01 | 9 / 9 |

Native timing used less area than ABC on 15 pairs and had lower delay
on nine. All four muxes were faster. All four adders were slower, with
the delay ratio rising from 1.74 at 32 bits to 3.78 at 256 bits.
At 256 bits the area ratio was 0.65 and the area-delay ratio was 2.44.
The native control shows how little of the median delay advantage can
be attributed to timing search. It improved delay on 11 pairs, tied on
six, and produced no additional deadline closures. All 19 completed
timing searches reported truncation.

## What to investigate next

1. Trace the offending nets and cell tables before changing load handling.
   Native timing rejected loads of 0.094 and 0.158 pF on the 128- and
   256-bit shifters, 0.085 to 0.745 pF on every ALU, and 0 pF on the
   16- and 32-bit multipliers. Area mapping completed on all eight.
   Test buffering on confirmed high-fanout nets and diagnose zero loads
   separately. Keep the characterization checks and compare against OpenSTA.
2. Compare alternative carry architectures on the four adders. Measure
   delay at matched area budgets and inspect the critical paths.
3. Profile timing search before raising its budget. Compare wall time
   and deadline closures against the area control on identical cases.

The 128- and 256-bit popcounts in both native flows and the 16- and
32-bit area-only multipliers passed simulation and native proofs but
exceeded the 15-second external proof limit. Their measured metrics
remain available in the raw rows. None enter paired comparisons.

## Reproduce

From the Rust workspace, supply the [pinned Nangate Liberty](NLDM.md#direct-mixed-library-import)
and a fresh output directory. Install Yosys with yosys-abc, Icarus
Verilog with vvp, OpenSTA, GNU timeout and GNU time at `/usr/bin/time`.
The report records tool versions, library and binary hashes and per-case
RTL and netlist hashes.

```sh
cargo build --release --locked -p synth-rs-cli
python3 -B benchmarks/qor.py /path/to/Nangate.lib build/qor --sta /path/to/sta --jobs 6
```

The runner writes logs, generated RTL, constraints, netlists, proof
inputs and `report.json`. It exits nonzero after writing the report if
any row lacks verification or measurement. This is expected for the
reference coverage above. Run the offline tests independently with
`python3 -B -m unittest discover -s benchmarks`.

## Measurement details

* The [runner](qor.py) generates unsigned wrapping adders, population
  counts, logical left barrel shifters, highest-index priority encoders,
  add/subtract/AND/XOR ALUs and 4-to-1 mux trees at 32, 64, 128 and
  256 bits. Unsigned multipliers at 8, 16 and 32 bits retain the full
  product. An unused clock port anchors the single 1 ns constraint.
* Both native flows import the combinational subset and use four-input
  cuts. The timing flow adds SDC and area recovery. ABC receives Yosys
  `synth -noabc` output, a 1000 ps target, INV_X1 driver and 5 fF load.
  Frontends, eligible cells and optimization models can differ.
* Yosys checks the emitted design and reports Liberty cell area.
  OpenSTA evaluates all netlists with the default wire load removed,
  50 ps input transition, zero external delay and 5 fF per output.
  Delay is the maximum data arrival in ns. Area-delay product uses that
  arrival and the unnormalized library area. These pre-layout estimates
  omit routing. Native arrival agreed within 0.017 ps on the 19 completed
  timing runs.
* Icarus compares each mapped netlist with source RTL on zeros, ones,
  every one-hot input and 128 seeded random vectors. Yosys builds a
  combinational miter from the RTL and mapped Liberty functions. ABC
  checks its single mismatch output. For ABC rows the gold side also
  uses Yosys `synth -noabc` to align arithmetic decomposition, so the
  proof shares that frontend. Native flows additionally require their
  built-in equivalence check.
* Synthesis wall time includes startup, mapping, native internal proofs
  and netlist output, with a 60-second limit. External evaluation is
  separate. GNU time reports maximum resident memory in KiB, without
  summing concurrent processes. Two six-worker runs reproduced all
  statuses, netlist hashes, areas and delays. The median native timing
  to ABC runtime ratio varied from 4.14 to 4.65. Use the default one
  worker and repeated runs for performance tuning.

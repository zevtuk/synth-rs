# R65 — OpenSTA on SG13G2 Ibex

Run from the Cargo workspace with Python 3.10+, Yosys and OpenSTA.
Generate the [R64 assemblies](../r64/README.md) once if they are absent.
The timing runner operates offline on their flattened Verilog and area
inventories. It reads the pinned PDK archive directly.

```sh
python3 -B benchmarks/r64/qualify.py --out build/r64
python3 -B benchmarks/r65/test_timing.py
python3 -B benchmarks/r65/run.py --input build/r64 --out build/r65
python3 -B benchmarks/r65/run.py --top-config icache --period 25 --out build/r65-sweep
```

Supply `--sta PATH` to select a particular OpenSTA executable. Existing
row directories are preserved. Each new row contains `summary.json`,
the reports, the exact netlist, the Liberty inputs, notices, generated
`ibex.sdc` and `timing.tcl`. From that directory, rerun the underlying tool
with `sta -no_init -exit timing.tcl`. The Python runner validates the reports
and produces the JSON. Success means the analysis completed with the
required evidence. Check negative slack and electrical violations separately.

## Timing scenario

This exploratory scenario uses the typical 1.20 V, 25 °C corner. The
default 20 ns clock and external budgets are assumptions. Change the period
with `--period`. The root drives four flops, the low-transparent enable
latch, the gate clock input and, with ICache enabled, all four SRAMs.
A combinational generated clock runs from the AND cell's A pin to X.
It follows the root waveform when enabled. Propagate both clocks through
the actual cells. No false paths or multicycle exceptions are applied.
The [SDC template](ibex.sdc) applies the following external budgets.

| Quantity | Assumption |
| --- | ---: |
| Root period and duty cycle | 20 ns, 50% |
| Input delay min / max, including reset release | 0.2 / 2 ns |
| Output delay min / max | −0.2 / 2 ns |
| Input and clock transition | 0.1 ns |
| Output load | 0.01 pF |

Use the full SG13G2 NLDM tables and library pin loads. The runner removes
only the two automatic wire-load selection attributes from the working
standard-cell Liberty copy. OpenSTA versions differ in their application
of the default wire-load model. No extracted interconnect or clock tree
is available. The R63 scalar metadata and R64 logic area projection do
not supply timing arcs.

## Results at 20 ns

OpenSTA 3.2.0 from [revision 80ffd6d](https://github.com/The-OpenROAD-Project/OpenSTA/tree/80ffd6de1bec95ecd3b2db9fecfd841543eb8b07)
and Ubuntu OpenSTA 2.0.17 agreed within 0.00007 ns on all 64 report
minima in the pinned run. Negative slack indicates a violation.

| Measurement | Default | ICache |
| --- | ---: | ---: |
| Gated flops | 2,154 | 2,539 |
| Root group setup / hold slack (ns) | −31.741 / 0.090 | −38.921 / 0.090 |
| Gated group setup / hold slack (ns) | −21.194 / −20.486 | −21.136 / −24.110 |
| Enable latch setup / hold slack (ns) | −2.181 / 0.323 | −5.959 / 0.323 |
| Reset recovery / removal slack (ns) | 17.867 / −20.944 | 17.867 / −24.677 |
| Gate load (pF), limit 0.300 | 6.827 | 8.047 |
| Gate slew (ns), limit 2.5074 | 27.457 | 32.362 |

The worst default setup path reaches an instruction address output.
The cache case reaches a data SRAM's memory enable. The single unbuffered
gate drives over 2,000 register clock pins in each design. Its load and
slew exceed the characterized range, so extrapolated delays are diagnostic.
A 25 ns cache run improved root setup slack to −33.921 ns while gated hold
stayed at −24.110 ns. Timing closure, a frequency rating and signoff require
further work on clock distribution, data fanout and physical implementation.

## Coverage

The runner checks the flattened inventory against R64 and verifies the
gate, latch and register clocks from Yosys connectivity. It requires both
min and max paths for the root and generated groups, the enable latch and
asynchronous reset. In the cache row it also requires 48 bank reports.
Each bank has setup and hold checks for address, data, memory enable,
write enable and read enable, plus min and max paths launching through
the macro's clock-to-output arc. The SRAM masks are static for these
full-word writes. The bank reports overlap the clock groups, so their
counts cannot be summed as unique violations.

An OpenSTA error, missing timing arc, missing report, clock mismatch or
unexplained coverage warning fails the run. Version 2.0.17 reports 222
and 865 unconstrained endpoints respectively. Each must resolve to a
constant through a literal, a tie cell or a constant-selected mux.
Version 3.2.0 reported none. The verbose coverage report is retained.

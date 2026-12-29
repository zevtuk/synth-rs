# P9 synthesis on third-party RTL

The [reference run](real-reference.json) compares the P8 release binary
at `63e2873` with Yosys/ABC across all 17 [pinned tops](external/README.md)
from PULP common_cells, Project F, verilog-axis, verilog-uart and PicoRV32.
The results support a timing advantage on popcount and expose gaps in
priority encoding and proof coverage. They do not establish an overall winner.

| Track | Configurations | Native verified | ABC verified | Verified pairs |
|---|---:|---:|---:|---:|
| Combinational, Nangate | 16 | 15 | 16 | 15 |
| Sequential, educational | 11 | 8 | 8 | 8 |

Each configuration has equal weight. Related widths share RTL, so the
15 timed pairs represent only six distinct tops. The ratios below are
medians of native divided by ABC on verified pairs. Lower is better.

| Metric | Median ratio | Native lower | Equal | Native higher |
|---|---:|---:|---:|---:|
| Combinational area | 1.000 | 4 | 4 | 7 |
| OpenSTA delay | 0.997 | 8 | 4 | 3 |
| Area × delay | 1.000 | 5 | 4 | 6 |
| Sequential design area | 1.015 | 3 | 1 | 4 |

Native met 1 ns on 15/15 paired designs and ABC on 14/15. Including
the unpaired 64-bit Gray decoder, both flows delivered 15 verified
designs within 1 ns out of 16 attempts.

## What to investigate

1. **Restore proof coverage first.** Native bitblast verification on
   `cc_gray_to_binary` at 64 bits exhausted the four-million learned
   literal budget. ABC closed at 0.546 ns. The budget exhaustion leaves
   correctness unknown. Investigate shared XOR subexpressions and proof
   decomposition with the existing limits and independent equivalence gate.
2. **Trace the 64-bit priority encoder.** Native area was 241.262 versus
   201.096 and delay was 0.833 versus 0.589 ns. At 32 bits native was
   slightly faster (0.631 versus 0.650 ns). Compare the critical paths and
   fanout at both widths before changing mapping costs.
3. **Check register elimination on the arbiter.** Native retained 11 DFFs
   versus seven. The four extra cells account for 16 of the 22.25 units
   of excess area. On UART TX both designs used 35 registers, while native
   used 39 muxes versus nine. Investigate enable inference separately.
4. **Retain the popcount results as regression cases.** All three native
   widths used less area and had lower delay. At 64 bits the balanced
   selection used 367.346 versus 385.434 area units and reached 0.811
   versus 1.103 ns, the only paired deadline difference.

Native rejected `axis_register` with a post-reset counterexample,
`axis_srl_fifo` at an initial block and `picorv32` at a preprocessor
directive. Yosys mapped all three. The suite lacks independent verification
contracts for these tops, so the archive labels those Yosys results
`no_verification_contract` and excludes them from ratios.

## Reproduction and interpretation

From the Rust workspace, use a fresh output directory and the
[pinned library and measurement environment](QOR.md). Yosys needs the
Slang plugin. No RTL downloads are required.

```sh
cargo build --release --locked -p synth-rs-cli
python3 -B benchmarks/real.py /path/to/Nangate.lib build/p9 --sta /path/to/sta --jobs 4
python3 -B -m unittest discover -s benchmarks
```

The runner verifies source hashes and writes the complete matrix to
`report.json`, retaining logs and netlists in per-flow directories.
Tool failures are evidence rows. Check coverage before comparing medians.
Synthesis time and peak RSS include native proof work and exclude external
checks. Parallel execution and different internal proof workloads make
these resource measurements descriptive only.

* **Combinational.** Wiring-only wrappers expose all outputs and add an
  unused timing clock. Five parameterized tops run at 8, 32 and 64 bits.
  The three-input stream filter runs once. Native uses timed `synth_auto`.
  Yosys uses Slang to resolve the packed arrays in `cc_onehot`, then
  flattened synthesis, ABC with a 1000 ps target and `clean -purge` to
  discard unused assignments that OpenSTA cannot parse. Both flows get
  180 seconds for synthesis. The shared evaluator checks mapped cells,
  Icarus simulation, ABC equivalence against source RTL and OpenSTA
  with 50 ps input transition, 5 fF output loads and no wire parasitics.
  Simulation enumerates all inputs through eight data bits and uses
  directed and seeded random vectors above that. Timing is pre-layout.
* **Sequential.** Use default parameters and the educational library
  with flip-flops. Both flows get 60 seconds for synthesis. Native uses
  the [M14 flow](m14.py), including the explicit active-high startup
  reset contract on arbiter, UART TX and axis_register. Yosys uses
  flattened synthesis, dfflibmap and ABC. Both emitted designs must
  pass the same mapped-cell checks, source and gate testbenches and
  bounded Yosys SAT checks. The [M12 windows](formal_m12.py) cover
  four to ten steps with design-specific constraints. Arbiter and UART
  TX use 12 steps with reset at step one and initial values removed
  for the proof. These checks provide bounded evidence only. This
  track makes no sequential timing claim.

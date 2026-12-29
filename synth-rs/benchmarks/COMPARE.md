# P1 mapped population counts

Run from the Cargo workspace. Use Python 3.10+, GNU timeout, Git, Icarus Verilog, a release
CLI and Yosys with yosys-abc on PATH. The reference tools were Yosys
0.71+207 (1813f7b2b) and ABC 1.01. The evaluator needs JSON area statistics
and the longest topological path report.

```sh
cargo build --release --locked -p synth-rs-cli
python3 -B benchmarks/test_compare.py
python3 -B benchmarks/compare.py build/popcount
python3 -B benchmarks/compare.py build/popcount-repeat --widths 32 64 --repeat 3
```

Use a new output directory per invocation. Each trial keeps its exact
source, mapped Verilog, logs, cell statistics and AIG miter. Only a complete
run produces `report.json`. It records commands, tool versions, the checkout
HEAD, binary and input hashes, area, cell counts, mapped depth, elapsed
milliseconds and proof results. HEAD may have local edits. The binary hash
identifies the actual build. Repetitions must emit byte-identical mapped
Verilog within each tool and width.

## Measurement contract

- Verify the [external archive](external/manifest.json), then change only
  the default input width in the original PULP cc_popcount. Use identical
  bytes and the same 24-cell educational Liberty file for both tools.
- Use the M12 direct synth-rs flow with four-input cuts. Run Yosys
  `synth -top cc_popcount` followed by ABC library mapping and cleanup.
  This compares whole flows. It cannot isolate which synthesis pass causes
  a difference.
- Read each emitted netlist in a separate Yosys process with library cells
  as black boxes. Check connectivity, collect Liberty area and cell counts
  with `stat`, and count mapped cell levels with `ltp`. Cross-check the
  synth-rs instance count and area against its own report.
- Require the 11 synth-rs stage proofs. Build a Yosys disagreement miter
  from each mapped design and its original source. Require the expected
  input count, one output and zero latches. For synth-rs, use the M13 ABC
  BDD proof and require a constant UNSAT result. For Yosys, group source
  additions with `alumacc` before bit lowering and require ABC `&cec -m`
  to report equivalence. The fixed-order BDD method exhausted the node
  budget at 128 bits on the Yosys result. Dynamic reordering exceeded
  180 seconds at 256 bits. Grouping enabled CEC to match carry logic.
- The Yosys proof shares arithmetic lowering with synthesis and could miss
  a shared bug. Run Icarus on both RTL and mapped Verilog against the M13
  `$countones` oracle. Check every weight, walking ones and zeros and
  1,024 deterministic random vectors. The simulations supplement the
  proofs and cannot establish exhaustive source-language correctness.
- Synthesis wall time includes process startup, writing Verilog and any
  internal proofs. The separate verification time covers building and
  solving the source miter. Simulation and measurement time are excluded. Compare repeated
  medians on an idle machine before drawing runtime conclusions.

## Reference measurements

| Input bits | synth-rs area | Yosys area | synth-rs levels | Yosys levels | synth-rs XOR + XNOR | Yosys XOR + XNOR |
|---:|---:|---:|---:|---:|---:|---:|
| 32 | 232.75 | 199.25 | 14 | 17 | 68 | 53 |
| 64 | 498 | 434.50 | 18 | 22 | 146 | 118 |
| 128 | 1,038.75 | 907.25 | 22 | 27 | 304 | 244 |
| 256 | 2,131.25 | 1,841 | 26 | 30 | 622 | 506 |

The synth-rs output uses more area and fewer cell levels at each width.
At 256 bits the 116 extra XOR/XNOR cells cost 232 of the 290.25 additional
area units. This motivates a controlled comparison of lowering and mapping
before changing either algorithm. The library has no characterized delays.
Cell levels cannot establish a timing advantage, and one circuit family
cannot establish overall synthesis quality.

The reference run used two trials per tool and width. All 16 trials passed
formal comparison and both simulations. Netlist hashes matched within each
pair of repeats. As a negative control, disconnect bit 5 of each 32-bit
mapped output and tie it to zero. Only the all-ones input should expose the
fault. The synth-rs miter returned SAT, the Yosys miter failed equivalence
and both mapped simulations rejected the result.

# P13 register enable selection

The [54-row run](enables-reference.json) repeats [P12](STATE.md) with
`techmap 4 -infer-enables` in the native sequential flow. UART TX was
the only design with a changed mapped netlist. All verification outcomes
and the other available netlist hashes, areas and delays stayed the same.
Eight of 11 sequential designs passed for each tool.

| UART TX implementation | Plain FF | Enabled FF | Total area |
|---|---:|---:|---:|
| P12 and P13 baseline | 35 | 0 | 482.00 |
| Direct feedback | 26 | 9 | 463.25 |
| Guarded feedback | 0 | 35 | 457.25 |
| Yosys/ABC | 26 | 9 | 382.50 |

The selected cover saves 5.13%. Its sequential area increases from
140 to 157.5 while combinational area falls from 342 to 299.75.
MUX2 count falls from 39 to 27. Yosys/ABC uses nine muxes and still
has a 74.75 unit advantage. These are educational Liberty areas.
The experiment provides no sequential timing result. The extra mapping
and proof work has a cost. UART TX synthesis took 2.63 s in this run
versus 1.56 s in the recorded P12 run, single samples under parallel load.

## Why the transform works

A direct hold mux `E ? X : Q` can use data X and enable E. In UART TX,
nine registers match directly. The other 26 have a gate that can force
the data even on a hold cycle. Dropping that condition from the enable
would lose the forced update.

| Original D | New D | New enable |
|---|---|---|
| `G & (E ? X : Q)` | `G & X` | `E OR !G` |
| `G OR (E ? X : Q)` | `G OR X` | `E OR G` |

Both gate orders and both feedback polarities work. Existing register
enables, clock edges, reset controls and other users of the mux stay
intact. The transition proof compares outputs and effective loads for
arbitrary matched state. When the enable count changes, simulation
signatures guide SAT decisions. The full miter must still be UNSAT.
On UART TX the initial structural search exhausted the four-million
learned-literal budget. The selected boundary proof used 9,079 learned
literals and 1,113 conflicts under the same limits.

## Selection and validation

The CLI starts from an existing legal untimed mapping. It tries all
direct matches, then all direct and guarded matches together. Each
distinct alternative runs constant propagation, DCE and hashing, replays
the active AIG passes, maps with the same cut size and rechecks equivalence.
The lowest strictly smaller total area wins within the depth limit.
Ties keep the earlier cover. Unsupported mappings and exhausted optional
proof budgets leave the incumbent available. Equivalence errors abort.
This search skips one-hot recoding and does not explore arbitrary
subsets of registers. Use `normalize_ff -guarded` before AIG construction
to request the bit transform alone.

The independent harness measures the selected netlist with Yosys, runs
31,245 UART TX vectors on source and mapped Verilog, and checks a
12-step Yosys SAT miter with reset asserted on the first edge and
comparison starting after that edge. This retains the existing startup
contract. The intermediate direct candidate has native proof coverage.

Use the [P9 environment](REAL.md#reproduction-and-interpretation) and a
fresh output directory. Compare `build/p13real/report.json` to the
committed references. The Python tests check the committed pair.

```sh
cargo build --release --locked -p synth-rs-cli
python3 -B benchmarks/real.py /path/to/Nangate.lib build/p13real --sta /path/to/sta --jobs 4 --prune-state --infer-enables
python3 -B -m unittest discover -s benchmarks
cargo test --release --locked --workspace
cargo test --release --locked --workspace -- --ignored
```

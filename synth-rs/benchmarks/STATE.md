# P12 unobservable register removal

The [P12 results](state-reference.json) repeat the [P11 suite](PREDECODE.md)
with `prune_state` after `const_prop; dce` in the sequential native flow.
The two changed netlists use six fewer flip-flops in total. The other
52 rows retained their outcomes and all available mapped hashes, areas
and delays. Both tools retain eight verified sequential designs out of 11.

| Design | P11 DFFs | P12 DFFs | Yosys DFFs | P11 area | P12 area | Yosys/ABC area |
|---|---:|---:|---:|---:|---:|---:|
| verilog-axis arbiter | 11 | 7 | 7 | 65.00 | 43.75 | 42.75 |
| Project F UART baud generator | 54 | 52 | 52 | 424.75 | 414.50 | 412.50 |

The arbiter saved 32.69% in area. Four DFFs account for 16 units of
the 21.25 saved. The UART saved 2.41%, including eight units from two
DFFs. Both designs still use slightly more total area than Yosys/ABC.
These are educational Liberty area units. The suite measures no
sequential timing.

## Why the registers disappear

* **Arbiter.** With round-robin selection disabled, the mask only feeds
  its own update logic after constant propagation. Its reset and feedback
  keep all four bits live under combinational DCE, which treats every
  register as an observable boundary.
* **UART.** The two counters add 25,770. Bit zero of this even increment
  is zero, so the low bit of each counter cannot generate a carry. Only
  the carry-out strobes are visible. The low bits can hold arbitrary
  values without changing either output.

The [control runner](state.py) uses the same P12 binary twice per case,
with pruning disabled and enabled. It wraps the pinned source and changes
one parameter. All eight emitted netlists passed native equivalence and
independent bounded Yosys SAT after a common reset. The controls are
separate from the suite medians.

| Configuration | DFFs before → after | Area before → after | Yosys steps |
|---|---:|---:|---:|
| Fixed priority | 11 → 7 | 65 → 43.75 | 12 |
| Round-robin enabled | 11 → 11 | 93.75 → 93.75 | 12 |
| Increment 25,770 | 54 → 52 | 424.75 → 414.50 | 10 |
| Increment 25,771 | 54 → 54 | 432 → 432 | 10 |

The round-robin and odd-increment netlists were byte-identical with and
without pruning. The original suite also ran 769 arbiter checks and
65,536 UART checks on both source and emitted Verilog with Icarus.

## Correctness argument

The [pass](../crates/passes/src/sequential/prune.rs) walks backward from
the port boundary through all gates and register inputs, including data,
enable, clock and reset. The visited set handles feedback cycles. State
outside that closure cannot affect an output at any future step.

For an independent check, the proof treats every omitted Q in the
reference as an arbitrary input and gives the candidate unused matching
pins. Retained Qs match by register cell ID. For arbitrary inputs and
state, SAT must prove equal outputs and equal effective data loads on
all retained registers. Clock sources, edges, reset conditions, polarity
and values must match. Thus equality of retained Qs is preserved across
events and suffices for output equality. The proof needs no constant
value for discarded state. The arbiter's existing first-edge reset
contract for RTL initialization still applies.

The CLI rechecks this relation against the original bitblast boundary
during `equiv`, then verifies the active bit, AIG or mapped result.
The independent Yosys checks are bounded. Negative tests inject data,
enable, reset, output and clock-edge errors and exercise SAT exhaustion.

## Reproduction

Use the [P9 environment](REAL.md#reproduction-and-interpretation) in a
fresh directory. The second command below records the main suite. The
third writes the combined report to `build/p12real/state.json`.

```sh
cargo build --release --locked -p synth-rs-cli
python3 -B benchmarks/real.py /path/to/Nangate.lib build/p12real --sta /path/to/sta --jobs 4 --prune-state
python3 -B benchmarks/state.py build/p12real
python3 -B -m unittest discover -s benchmarks
cargo test --release --locked --workspace
cargo test --release --locked --workspace -- --ignored
```

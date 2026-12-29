# P14 area recovery for sequential designs

The [paired run](cut-recovery-reference.json) repeats [P13](ENABLES.md)
with the same scripts, libraries, tool versions and verification contracts.
Five of eight verified sequential designs use less area, with unchanged
mapped depth. The other 49 rows retain their outcomes and all available
mapped hashes, areas and delays. The same three sequential designs still
lack verified comparisons.

| Design | P13 area | P14 area | Yosys/ABC area | Native depth before and after |
|---|---:|---:|---:|---:|
| sqrt_int | 327.50 | 327.00 | 339.00 | 16 |
| bitmap_addr | 2651.75 | 2651.00 | 2790.50 | 88 |
| uart_baud | 414.50 | 412.50 | 412.50 | 21 |
| display_480p | 535.75 | 529.00 | 507.50 | 16 |
| uart_tx | 457.25 | 454.25 | 382.50 | 19 |

The largest relative reduction is 1.26% on display_480p. UART TX still
uses 18.76% more area than Yosys/ABC. Register area and enable choices
were unchanged. These results use the educational library and structural
cell levels. Sequential timing remains unmeasured.

## Why revisit the mapping

The beam ranks unfinished covers using tree costs. A shared driver can
appear in several trees, even when one instance would serve all of them.
Discounting each dependency by its graph fanout proved unreliable in an
exploratory run. UART TX rose to 465 units and bitmap_addr exhausted its
SAT budget. Actual sharing depends on the selected cuts and polarities.

P14 instead tracks which literal drivers are in use and tries alternate
cuts after beam pruning. Each trial pays only for drivers it brings into
use and gets credit only for drivers it makes dead. Two bounded sweeps
limit search work. A local saving can disappear when multiple cell outputs
share a physical instance. The mapper therefore requires strictly lower
assembled area and no increase in depth. Both constraints apply within
each enable candidate. P13 then compares their total areas as before.

The baseline must pass both native proofs. The alternative must also
prove every AIG root and the completed netlist against the bit design.
Exhausting the optional proof budget retains the baseline. Counterexamples
abort mapping. This adds work. UART TX synthesis took 3.31 s versus 2.63 s
in P13, single samples with four benchmark jobs. The timed mapper and
standalone combinational covering API keep their existing search.

## Independent checks and controls

The harness measured final area using Yosys and checked the five changed
designs on 520,993 simulation vectors in total, plus their existing
bounded SAT checks. UART TX retains its first-edge reset assumption.

A second experiment enumerates all 125 operator triples in
`q <= (q X a) Y (a Z b)` at each of four and eight bits, using
`&`, `|`, `^`, `+` and `-`. Both binaries run the same basic AIG flow
with native equivalence checks. Area dropped in eight four-bit and
17 eight-bit cases. The other 225 tied. These controls exercise shared
inputs and arithmetic feedback. They have native proof coverage only.

## Reproduction

Use the [P9 environment](REAL.md#reproduction-and-interpretation) and
a fresh benchmark directory. Build commit `8087c0e` separately and keep
its release executable as `/path/to/p13-synth-rs`. Run from the P14
Rust workspace. The second script writes `build/p14real/cut-recovery.json`.

```sh
cargo build --release --locked -p synth-rs-cli
python3 -B benchmarks/real.py /path/to/Nangate.lib build/p14real --sta /path/to/sta --jobs 4 --prune-state --infer-enables
python3 -B benchmarks/cut_recovery.py /path/to/p13-synth-rs build/p14real/report.json
python3 -B -m unittest discover -s benchmarks
cargo test --release --locked --workspace
cargo test --release --locked --workspace -- --ignored
```

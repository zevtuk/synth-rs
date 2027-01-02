# R83 · OpenTitan maximum tree equivalence

[Measurements](table.md) · [Raw runs and proof transcript](results.json) · [Reviewed source archive](../r75/manifest.json)

The slang path now qualifies the R75 `prim_max_tree` with 32 eight-bit inputs.
The native frontend still rejects preprocessing. This result covers one
configuration and the educational library.

## What changed

At 5,165 bit wires the tree fell below the 65,536-wire partition threshold.
The whole miter had to relate borrow logic to a priority mux implementation
across several levels of selections. It exhausted the learned-literal budget
after 25,226 conflicts. A four-input variant also
exhausted the budget, so the new trigger follows the selector logic.

The checker now uses the [R41 proof](../../../docs/synth-rs/IR_SPEC.md#r41-partitioned-word-to-bit-equivalence)
when a combinational path leads from an ordering comparison to a mux selector.
It stops at register boundaries. Memory and explicit cofactor checks keep
their existing paths. The checker discharged 2,548 cell obligations with
60 SAT searches and 2,488 exact CNF reuses. The original limits of one
million decisions, 100,000 conflicts and four million learned literals
apply across all those searches and any whole-miter fallback.

## Reading the measurements

The table reports medians from three alternating pairs on a Ryzen 9 3900X.
Peak RSS is the largest Linux wait4 measurement per binary. CLI wall time
covers process start through exit. The old binary stopped during bitblast.
The new binary completed mapping, export and final equivalence. The two
wall times therefore measure different amounts of work. Word proof time
comes from the R66 proof.word span. SAT time and counters cover just that
proof. The separate final mapped proof returned UNSAT with 21,419 decisions,
3,267 conflicts and 32,461 learned literals.

## Controls and replay

* Icarus source and mapped simulations matched an independent Python maximum
  on all 420 R75 vectors, including ties. The lowest valid index wins ties.
  With no valid input, the reference selects index zero and deasserts validity.
* Changing the NAND2 driving `max_valid_o` to AND2 gave a Yosys SAT witness
  for zero data and no valid inputs. Icarus replayed validity one instead
  of zero. The Rust regression also swaps a mux's data inputs and requires
  a full-boundary witness.
* A one-literal budget returned unknown at partition 1564 before export.

Run from the Rust workspace on Linux with the R75 tools and slang installed.
Use fresh output directories. The live check verifies the pinned netlist,
simulation, mutation and exhaustion. The archive audit checks the paired runs.

```sh
export SLANG_PREFIX="$PWD/build/install"
cargo build --locked --release -p synth-rs-cli --features slang
python3 -B benchmarks/r83/qualify.py build/r83-live
python3 -B benchmarks/r83/summary.py | diff -u benchmarks/r83/table.md -
```

For paired measurements build the same release CLI from revision
`1666db8109b42731611602546a34ebf11dc3d6d4` in a separate checkout.
Pass its path via `--before /path/to/old/synth-rs` to qualify.py.
The archive records both executable hashes. Timings are observations
and have no CI threshold.

# Finishing M3

[Start here](RESUME.md) · [Decisions through M3.8](DESIGN_DECISIONS.md) · [Curriculum §5](CURRICULUM.md) · [IR spec §§5 and 8](IR_SPEC.md)

**Status at handoff.** These are the two pending steps of the M3 brief.
The user has requested a handoff. Wait for an implementation request
before starting them. The outcomes and safety properties below come from
the milestone plan. Specific rewiring strategies and CLI state choices
are proposals for the next implementer.

| Pair | Outcome | Status |
|---|---|---|
| M3.1–2 | Bit IR, builder and validator | Committed in `e6d2cac` |
| M3.3–4 | Wiring, reductions, muxes, logic, arithmetic | Committed in `e6d2cac` |
| M3.5–6 | Comparisons, shifts and DFFs, full word-to-bit integration | Committed in `e6d2cac` |
| M3.7–8 | Constant propagation and dead-code elimination | Committed in `e6d2cac` |
| M3.9 | Deterministic structural hashing | Pending |
| M3.10 | Pass orchestration, statistics, bit simulation Verilog and regressions | Pending |

## Current entry points

From the Cargo workspace, inspect [passes/src](../../synth-rs/crates/passes/src),
[bit IR](../../synth-rs/crates/ir/src/bit.rs),
[validation](../../synth-rs/crates/ir/src/bit_validate.rs) and
[pass tests](../../synth-rs/crates/passes/tests). The library sequence today is

```rust
let (bits, lower_stats) = passes::bitblast(&word)?;
let (folded, propagation_stats) = passes::const_prop(&bits)?;
let (live, removal_stats) = passes::dce(&folded)?;
```

Each call takes immutable input. `BitLowerPass::run` supports a custom
bit budget. Both cleanup passes call `stats::run_pass`, which validates,
clones, transforms, validates again and measures before/after counts.
The closure returns a changed-cell count. Extend that helper deliberately
if a new pass needs fallible logic. Its proof status remains `NotProven`.

## M3.9 · Structural hashing

**Goal.** Share identical primitive networks deterministically. Example:
`a & b` and `b & a` can feed different consumers from one AND gate. A
matching pair of gates can in turn make two downstream cones identical.
Structural comparison does not establish general Boolean equivalence.

Suggested implementation in `crates/passes/src/hashing.rs`, exported
alongside `const_prop` and `dce` with the same result shape.

1. Traverse validated combinational cells in dependency order. A stable
   tie-break such as lowest ready cell ID is already available. Use IDs
   for identity. No reliance on dense vector positions or hash iteration.
2. Resolve input IDs to earlier representatives before creating a key.
   Include primitive kind and full ordered operand tuple. Sort the two
   operands of commutative gates only. Preserve mux select, true and false
   order. Keep zero and one distinct. Use full key equality.
3. Treat each primary input and each DFF Q as an independent source. Never
   merge state, even with identical D and control wiring. Preserve clock,
   edge, reset policy, per-bit reset value, enable and D/Q correspondence.
4. Choose and document the observable-boundary policy. One conservative
   option keeps output and register-pin bit IDs through buffers, rewires
   internal combinational consumers to representatives and removes
   redundant unreferenced drivers and bits. The IR also permits multiple
   output loads of one net. Another valid design remaps loads explicitly.
   Preserve external port ordering, widths, direction, names and semantics
   in either case. Keep surviving IDs stable and retain provenance.
5. Ensure actual redundant cells disappear. If cleanup uses a second DCE
   sweep, make that visible in the API and statistics. Distinguish merged
   gates from leftover boundary buffers. Report exact changes with tests.

**Acceptance cases.** Reversed operands, duplicate multi-level networks,
asymmetric mux inputs, distinct gate types, repeated operands, same-valued
constants, shared outputs, direct input-to-output paths, sparse IDs,
feedback through registers, unobserved state, malformed inputs and repeat
runs. Include a known count reduction. Compare outputs and DFF data and
control functions for matched primary inputs and state. Validate the
result. Preserve the M3.7–8 checks when extending the test pipeline.

## M3.10 · CLI and differential simulation

The following script was proposed during the M3 brief. Only its M2 verbs
work at the checkpoint. The four new verbs and their exact behavior need
implementation and documentation.

```sh
target/debug/synth-rs -p "read_verilog examples/and_gate.sv; synth; bitblast; stat; const_prop; dce; hashing; stat; write_verilog build/optimized.v"
```

- **CLI.** Add the `passes` dependency to
  [cli/Cargo.toml](../../synth-rs/crates/cli/Cargo.toml). Extend the
  [script session](../../synth-rs/crates/cli/src/main.rs), help, command
  dispatch, errors and tests. Keep the existing `synth [-top name]` path.
  Recommended semantics keep the word result and an optional active bit
  result. Successful re-synthesis clears stale bit state and pass history.
  Define whether repeated bit-blasting restarts from the word netlist.
  Reject missing prerequisites and unexpected arguments. Commit a new
  session result only after success.
- **Statistics.** Show lowering counts and per-pass before/after cells,
  bits, registers, depth, changes and proof status. Preserve source and
  word summaries. Do not interpret primitive depth as delay or counts
  as area.
- **Simulation output.** Extend [emit](../../synth-rs/crates/emit/src/lib.rs)
  to render validated bit IR. Keep M2 word emission available. Document
  the new unmapped simulation form alongside IR_SPEC §§8.4 and 9.4.
  Explicitly label bit simulation output. Handle sparse bit IDs, shared
  loads, repeated output bits, scalar ports, input aliases, escaped public
  names and generated-name collisions. Preserve LSB-first packing,
  nonblocking updates, reset priority, edge, polarity, enable and hold.
  Keep the existing atomic file replacement and error behavior.
- **Regression harness.** [diff_test.sh](../../synth-rs/scripts/diff_test.sh)
  currently checks a word-specific marker. Preserve that check for M2
  and add a distinct bit-mode assertion so word fallback cannot pass a
  bit test. Test source, word, lowered bit and optimized bit Verilog with
  the same self-checking bench. Keep the binary override and custom inputs.
  Use the AND gate, [controls](../../synth-rs/examples/controls.sv),
  [comb and bank](../../synth-rs/crates/elaborate/tests/fixtures) and the
  mixed-width arithmetic fixture in
  [bitblast.rs](../../synth-rs/crates/passes/tests/bitblast.rs).
- **Evidence.** Extend `stages()` and the bank trace to include hashing.
  Use the independent test-only simulator under `tests/support/`. Its
  vectors use u128 and dense builder IDs with holes. Avoid allocating a
  vector indexed by an arbitrary external maximum ID in production.
  Include deterministic repeated emission, staged command errors,
  failing writes and no partial files. Retain frontend and M2 failure
  tests. Rerun the [full baseline](RESUME.md) and report exact results,
  changes by stage, assumptions, limitations and commands.

Keep M3 limited to bit-level implementation and simulation. No AIG, mapping,
SAT proof, timing claims or production netlist claims yet. Update the
workspace README, pass notes and this handoff when the interface is settled.
If asked to commit M3, inspect both tracked and untracked files. The work
spans the lockfile, IR, passes, and eventually CLI, emitter, harness and
docs. Exclude build artifacts. Check the staged diff and tests before the
milestone commit. Ask for a push only if remote publication is desired.

## Beyond M3

The [curriculum](CURRICULUM.md) contains the detailed briefs and acceptance
criteria. These milestones remain planned.

| Milestone | Agreed direction |
|---|---|
| M4 | Combinational equivalence in `passes`, explicit primary and register boundary matching, miter, Tseitin CNF, in-repo deterministic CDCL SAT, witness replay and mandatory gates on functional passes. Only UNSAT proves the encoded scope. Fail closed on unknown or error. |
| M5 | AIG construction with complemented edges, Boolean rewriting and sweeping under equivalence checks. |
| M6 | Validated Liberty subset, cuts, library covering and mapped standard-cell Verilog with sequential cell semantics. |
| M7 | Sequential normalization, FSM and memory work with explicit reset assumptions and sequential evidence. |
| M8 | Pre-layout timing and area estimates, defined constraints and documented model limits. |
| M9 | Capability and evidence inventory, external flow integration and tape-out boundary documentation. |

M4 compares outputs and per-register next-state and control functions with
matched Qs as inputs. Check clock and reset metadata separately. This gives
a one-step boundary under explicit assumptions. Re-encoding or retiming
needs a separate argument. Continue behavioral simulation alongside proof.

# Bit lowering and optimization (M3.3–M3.10)

Call `passes::bitblast(&word)` for a new validated bit netlist and
`BitLowerStats`. The input is immutable. The default budget is 1,000,000
bits including temporaries. Use `BitLowerPass { max_bits }.run(&word)`
to change it. Exceeding the budget returns `E_LIMIT` without a partial result.

Each word signal gets a distinct LSB-first group. Ports retain their
source names and order. Buffers implement wiring between groups. Reductions
use balanced trees, with a final inversion for negative reductions and
logical NOT. Addition uses ripple carry. Subtraction inverts the second
operand and sets carry-in. Negation flips bits above the lowest set bit.
Multiplication adds shifted partial products and discards terms above
the result width. All arithmetic wraps at the word width. Signed extension
must already be explicit in the input.

Equality reduces XOR differences. For ordering, the highest differing bit
decides the result, with reversed priority at a signed operand's sign bit.
Variable shifts use a barrel shifter. Amounts are unsigned regardless of
the amount signal's signedness. Amounts at least as large as the data width
fill the result with zeros or, for arithmetic right shift, the sign bit.

Each word DFF becomes one register per bit. All bits share the original
clock, edge, optional reset signal and polarity, and optional active-high
enable. Reset values are read from the least significant end of the word
literal. The bit netlist preserves feedback through state elements.

The [CLI](../../README.md) exposes each pass and can emit either IR for simulation.

Run from the Cargo workspace with Icarus and vvp available for the ignored tests.

```sh
cargo test --locked -p passes --test bitblast -- --include-ignored --nocapture
```

The tests evaluate primitive gates against integer reference operations.
Icarus runs the original datapath, mixed combinational design and generated
register bank against expected values from a test-only bit simulator.
The register trace initializes all state by reset before comparison and
samples both clock edges and between edges. Formal equivalence starts at M4.

## Optimization passes

```rust
let (bits, lowering) = passes::bitblast(&word)?;
let (folded, propagation) = passes::const_prop(&bits)?;
let (live, removal) = passes::dce(&folded)?;
let (shared, merges) = passes::hashing(&live)?;
```

All three optimizations validate before and after transforming a private copy.
Constant propagation simplifies gates in topological order, bypassing
buffers on combinational inputs and retaining each destination ID.
Register outputs remain unknown even when the register inputs are constant.
DCE walks the validated cell list in reverse from every output and all
register pins. It preserves unused inputs, unobserved registers, and all
surviving IDs and source locations. IDs may have gaps after removal.

Hashing keeps the first combinational driver in validated dependency order.
Its key combines the primitive kind with resolved input IDs. Sorting the
two operands of commutative gates allows `a & b` and `b & a` to share.
Mux operands stay ordered. Each merged driver and its bit disappear.
Consumers, output positions and DFF inputs refer to the surviving bit.
Q bits remain independent. Changes count merges, excluding load edits.
There is no hidden cleanup pass. A different Boolean decomposition can
compute the same value and still have a different key.

Each optimization reports cell, bit and register counts, combinational depth and
the number of cells rewritten or removed. Depth counts buffers as one stage
and constants, primary inputs and register outputs as zero. The statistics
do not estimate mapped area or timing.

Run `cargo test --locked -p passes -- --include-ignored --nocapture` to
exercise the targeted pass tests and compare all three results
against the original on the vector and trace suites.

## Comparing bit designs (M4.1–M4.2)

`passes::equiv` compares two validated designs with the M3 port interface
and stable DFF cell IDs. For example, given `bits` and `shared` above, try
one all-zero assignment and cross-check the miter against direct evaluation.

```rust
use passes::equiv::{Boundary, Sample};

let pair = Boundary::new(&bits, &shared)?;
let miter = pair.miter()?;
let assignment = vec![false; pair.sources().len()];
let sample = pair.evaluate(&assignment)?;
assert_eq!(miter.evaluate(&assignment)?, sample != Sample::Agree);
if let Sample::Different(pins) = sample {
    println!("{pins:?}");
}
```

Read `pair.sources()` in order to construct an assignment. Primary inputs
come first in port order, LSB first, followed by arbitrary Q values in
ascending DFF cell ID order. There is no clock event or assumed reset.
`pair.observables()` lists output positions and register data, enable and
reset pins. Repeated port loads have separate labels. Interface, clock,
reset metadata and assignment-size mismatches return `E_EQUIV`. Invalid
netlists keep their IR diagnostics.

`miter.netlist()` contains two disjoint copies of the combinational logic
with shared sources and one output. `miter.differ()` identifies its root
bit. A true value means at least one observable differs. Direct evaluation
reports the corresponding labels and values on both sides. Each result
covers one assignment.

Run `cargo test --locked -p passes --test equiv` for the comparison suite.

## Tseitin CNF (M4.3–M4.4)

`Encoding::new(net)` validates a combinational bit netlist and describes
all legal evaluations in conjunctive normal form (CNF). Each clause is
an OR of literals. All clauses must hold. Raw DFFs return `E_EQUIV`.
Use `Boundary::miter()` first so each pair of corresponding Qs becomes a
shared free input.

```rust
use passes::equiv::Encoding;

let circuit = Encoding::new(miter.netlist())?;
let query = miter.disagreement_cnf()?;
let root = query.variable(miter.differ()).unwrap();
assert_eq!(query.cnf().clauses().last().unwrap(), &[root.positive()]);
assert_eq!(query.cnf().clauses().len(), circuit.cnf().clauses().len() + 1);
```

The extra unit clause requires a difference. Omitting it would let any
consistent evaluation satisfy the formula, including one where both
designs agree. The API constructs the query and checks supplied models.
The CDCL API below searches this formula.

- `Var::index()` indexes a complete Boolean model. Variables are dense
  and zero-based in ascending bit ID order. Use `variable(bit_id)` for
  lookup. A literal carries a variable and polarity. `!` flips polarity.
- `sources()` gives the variables in input port order. For a miter this
  matches `Boundary::sources()`, including Qs. Unused inputs still have
  variables.
- `cnf().is_satisfied_by(&model)` checks every clause and requires the
  exact model width. `source_assignment(&model)` rejects invalid models
  and returns the values in replay order for `pair.evaluate(&inputs)`.

Run `cargo test --locked -p passes --test cnf --test equiv -- --nocapture`
to check gate tables, enumerate tiny formulas and print larger query sizes.

## SAT decisions and propagation (M4.5–M4.6)

The low-level API borrows an immutable formula. Using the disagreement
query from above, inspect the first branch and return to level zero.

```rust
use passes::equiv::sat::{Solver, State};

let mut solver = Solver::new(query.cnf());
if let State::Branch(lit) = solver.state() {
    solver.decide(lit)?;
    println!("{:?} after one decision", solver.state());
    solver.backtrack(0)?;
}
```

Construction propagates unit clauses at level zero. Each valid decision
starts a level and propagates until no new assignment is forced or a
conflict occurs. The suggested branch sets the lowest free variable
to false. A caller can choose either polarity of any free variable.

- `State::Conflict(id)` identifies a false clause at the current level.
  Other branches may still work. Undo at least one level to leave a
  non-root conflict. A root conflict persists across `backtrack(0)`.
- `State::Branch(lit)` gives the next deterministic suggestion.
- `State::Complete` means every variable has a value without conflict.
  Full model validation and replay remain necessary for a witness.

`trail()` lists true literals in assignment order. `assignment(var)`
returns the value, level and optional forcing clause index. Decisions
have no reason clause. Clause indices start at zero. `stats()` counts
decisions, implied assignments including root units, watch visits,
watch moves and conflicts across all branches. Backtracking preserves
the counters and watch positions.

Run
`cargo test --locked -p passes --lib equiv::sat -- --nocapture` to compare
watched propagation with the full-scan reference.

## CDCL search and witness replay (M4.7–M4.8)

Call the checker explicitly on two validated bit designs. The example
uses the lowered and optimized netlists from the optimization section.

```rust
use passes::equiv::{sat::Limits, Boundary, Verdict};

let pair = Boundary::new(&bits, &shared)?;
let report = pair.check(Limits::default())?;
match report.verdict {
    Verdict::Equivalent => println!("UNSAT for the matched boundary"),
    Verdict::Different { assignment, differences } => {
        for (source, value) in pair.sources().iter().zip(assignment) {
            println!("{:?} = {value}", source.label);
        }
        println!("{differences:?}");
    }
}
```

`Boundary::check` asserts the miter root and uses deterministic decisions
suggested by local gate truth tables. These hints change only search order.
The solver learns clauses from contradictions, backjumps and resumes
propagation. A level-zero conflict yields UNSAT. For SAT, the model must
satisfy the original CNF and its input projection must reproduce a true
miter root and a difference on the original designs. A failed replay
returns `E_EQUIV`. Inspect `report.stats`, `report.variables`, `report.clauses`
and `report.limits` for the search metrics and input size.

For the unmodified formula with ordinary lowest-index branching, use
`sat::solve(query.cnf(), limits)`. This lower-level API returns a full
model or UNSAT. Only the boundary checker performs circuit replay.

The default per-query limits are 1,000,000 decisions, 100,000 conflicts
and 4,000,000 retained learned literals. Search exhaustion returns
`E_LIMIT` with the counters and no verdict. The limits count deterministic
work and storage units. They provide no wall-clock or total memory bound.
The solver retains all learned clauses and emits no proof certificate.

The scope is two-state combinational equivalence or one-step equivalence
with matched registers and arbitrary shared Q values. State recoding and emitted
Verilog lie outside this boundary.

Run `cargo test --locked -p passes --test equiv check_optimization_miters -- --nocapture`
for the twelve fixture proofs.

## Mandatory pass checks (M4.9–M4.10)

`bitblast` evaluates an independent symbolic [word reference](src/equiv/word.rs)
and checks a complete, distinct wire mapping. Every signal bit becomes
an observable, even for internal logic with no path to a port. Register
Qs correspond by word signal and position. The ordinary port and DFF
checks also apply. The reference shares bit primitives and the checker
with production, so independent simulation remains valuable.

`const_prop`, `dce` and `hashing` check the candidate against the pass
input. Internal wires may disappear during optimization. The observable
outputs, register functions and metadata must still agree. Even an unchanged
candidate goes through verification. Success returns `ProofStatus::Equivalent`
and `proof_stats` with the boundary size, CNF counts, limits and search
counters. `NotProven` is the default for empty statistics.

Use `BitLowerPass::run_with_limits`, `const_prop_with_limits`,
`dce_with_limits` and `hashing_with_limits` to supply explicit SAT limits.
`passes::require_equivalent(&bits, &shared, limits)?` provides the same
failure behavior for a separate check. SAT returns `E_EQUIV` with labeled
source values and differences. Use `Boundary::check` for structured
witness data. The CLI harness runs this extra comparison via `equiv`
after checking each pass. See the [measured results](../../../docs/synth-rs/RESUME.md).

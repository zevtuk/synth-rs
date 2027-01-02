# Bit lowering and optimization (M3.3–M3.10)

Call `passes::bitblast(&word)` for a new validated bit netlist and
`BitLowerStats`. The input is immutable. The default budget is 1,000,000
bits including temporaries. Use `BitLowerPass { max_bits }.run(&word)`
to change it. Exceeding the budget returns `E_LIMIT` without a partial result.

Each word signal gets a distinct LSB-first group. Ports retain their
source names and order. Buffers implement wiring between groups. Reductions
use balanced trees, with a final inversion for negative reductions and
logical NOT. Addition defaults to ripple carry. Subtraction inverts the second
operand and sets carry-in. Negation flips bits above the lowest set bit.
Multiplication adds shifted partial products and discards terms above
the result width. All arithmetic wraps at the word width. Signed extension
must already be explicit in the input.

Use `BitLowerPass::run_with_adder` or `bitblast -adder prefix` to select
a Brent-Kung network. The hybrid mode combines four-bit blocks with a
prefix tree between blocks and ripple carry inside each block. Both
handle incomplete blocks, discard overflow and leave multiplication's
internal additions unchanged. The lowerer recursively reduces and
distributes group carries. The symbolic reference independently scans
bits in order, maintaining a stack of adjacent intervals. This exposes
corresponding carries to SAT without assuming any signal is equivalent.
See the [independent RTL checks](../../benchmarks/CARRY.md).

The shared option (`Adder::Shared` or `bitblast -adder shared`) factors
the widest eligible mux into one prefix adder. It requires a sum and
difference at least four bits wide, with the same operands, used only
by that mux. The selector must trace through copies or slices to an input
bit. Addition may swap the operands and either mux polarity works. The
remaining arithmetic uses ordinary prefix lowering.

For subtract mode `m`, compute `a + (b XOR {W{m}}) + m` modulo the word
width. The low sum bit simplifies to `a[0] XOR b[0]` and its carry is
`b[0] ? a[0] : m`. Both original arm signals are retained for the word
proof. Dead-code elimination then removes their unused logic.

The word reference still computes both operations and the mux. The SAT
checker tests the complete disagreement formula with the selector source
fixed first to zero and then to one. Both searches must prove UNSAT within
one combined decision, conflict and learned-literal budget. Simulation
under each source value guides branching. A SAT model from either branch
must replay on the original designs. See the [area and timing results](../../benchmarks/SHARING.md).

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

For explicit state removal, `sequential::prune_state` crosses DFF inputs
while tracing observable dependencies. It returns `None` when no registers
can be removed. A changed design includes the removal count and proof
statistics. `sequential::require_state_projection` verifies the retained
state relation for arbitrary discarded Qs. The ordinary matched-register
checker remains strict. See [P12](../../benchmarks/STATE.md).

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

Binary clauses always watch both literals. Each watch stores the clause ID
and the XOR of the two literal indices, so propagation recovers the partner
without fetching the clause. The ID still supplies the implication reason
or conflict. Ternary clauses test only
the unique unwatched literal for replacement. Larger clauses use a
linear scan. The [M10 propagation profile](../../../docs/synth-rs/M10.md#m107--sat-propagation-profile)
groups visits by clause width and outcome, including learned clauses.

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

For candidates of at least 65,536 bits, [R41](src/equiv/word/partition.rs)
checks word cells in dependency order and reuses exact UNSAT formulas.
Each local query assumes equality only at matched inputs, Qs and earlier
proved bits. A local witness triggers the complete miter with the remaining
budget. Memory and split-selector proofs retain the whole-design path.
See the [Ibex regression](../../benchmarks/r31/README.md#r41-partitioned-bitblast-proof).

For word designs containing multiplication, bitblast also uses the
existing deterministic simulation signatures to suggest SAT decisions
after structural probes. The reference sums full-width rows while
the lowerer commits low bits early. These different structures can
obscure corresponding internal gates. No signature match is assumed
equal. Each proof keeps its search budget and requires full-boundary
replay for counterexamples. See the [M12 comparison](../../../docs/synth-rs/M12.md#m128--native-mapping).

[M13](../../../docs/synth-rs/M13.md) extends the equivalence probes
with 256 growing source prefixes and their complements alongside
1,024 deterministic pseudorandom patterns. This exercises extreme
population counts. Signatures only guide decisions. The separate AIG
sweep simulation and per-query proof limits are unchanged.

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

## Verified bit-to-AIG lifting (M5.3–M5.4)

From a validated bit design, use the library API below.

```rust
let (graph, stats) = passes::aig(&bits)?;
let assignment = vec![false; graph.inputs.len()];
let sample = passes::aig::simulate(&graph, &assignment)?;
assert_eq!(sample.len(), graph.roots().count());
assert_eq!(stats.proof, passes::ProofStatus::Equivalent);
```

For explicit budgets use `AigPass.run_with_limits(&bits, limits)`.
Run `passes::aig::require_aig_equivalent(&bits, &graph, limits)` to check
an existing graph. The source bit design supplies the external port
layout. Its input identities and DFF cell IDs establish correspondence.
External outputs are paired by flattened position. Names are for display.

The [lift](src/aig/lift.rs) orders data inputs by port and bit, LSB first,
followed by arbitrary Q values in DFF ID order. Clock pins use the original
bit ID in DFF metadata. A clock-only bit consumes no AIG input. A port
that also drives data retains a literal for that use. Output aliases keep
all their positions. The simulator returns output bits followed by D,
optional enable and optional reset for each DFF. These are pin functions
before applying polarity, reset priority or a clock edge.

The [verification adapter](src/aig/verify.rs) reads the finished graph
and builds explicit AND and NOT gates for M4. It restores the DFF IDs and
clock connections and supplies the original port grouping. M4 checks the
metadata and solves the miter. On SAT the adapter also replays the model
through the direct AIG simulator. Any disagreement between the simulator
and adapter is an error. Only UNSAT releases the lifted graph.

At 65,536 bit wires the [partition checker](src/aig/partition.rs) starts
using local SAT queries over the original AND definitions. It checks the
compaction map against the active graph and matches all boundary pins.
It shares the [budget and exact CNF cache implementation](src/equiv/partitions.rs)
with word lowering. Each pass starts with a fresh budget and cache.
A failed correspondence or local SAT result triggers the full comparison.

`stats.after.ands` counts live AND nodes. Literal counts include two
fanins per AND and each output and DFF sink occurrence. Depth counts
AND levels from inputs, Qs and constants at zero. Inversion is free in
this model. The bit and AIG representations use different primitives,
so an increase in depth at conversion alone says little about timing.

Run `cargo test --release --locked -p passes --test aig -- --nocapture`
for the fixture proofs, exhaustive primitive and state checks, fault
injection and budget tests.

## Balancing and cuts (M5.5–M5.6)

```rust
use passes::aig::{balance, enumerate_cuts};

let (balanced, report) = balance(&graph)?;
let cuts = enumerate_cuts(&balanced, 4)?;
for node in &balanced.and_nodes {
    let choices = &cuts[node.id.0 as usize];
    println!("{:?} has {} cuts", node.id, choices.len());
}
```

[Balancing](src/aig/balance.rs) collects AND terms along positive,
single-use internal edges. Outputs, DFF sinks, shared nodes and inversions
end a tree. The two terms with the lowest current levels combine first.
A late input can therefore join near the root. The canonical builder
shares identical pairs and prunes dead logic. Every input keeps its ID.
`report.mapping` maps each old positive node to its surviving literal,
with `None` for absorbed or pruned intermediates. Cut tables belong to
one graph, so recompute them after changing the graph.

`balance_with_limits(&graph, limits)` accepts explicit solver budgets.
The [graph comparison](src/aig/verify.rs) uses a common layout for the
two M4 views and replays SAT witnesses directly on both graphs. Call
`require_graph_equivalent(&before, &after, limits)` for a separate check.
Even if the counts stay unchanged, balancing requires UNSAT.

[Cut enumeration](src/aig/cuts.rs) is a read-only analysis. Choose
`k` from 1 through 4. Each cut is an inclusion-minimal set of at most
`k` nodes intersecting every path from a primary input to the root.
A register Q is an input. Node zero has the empty cut with truth zero.
Every other node has the unit cut containing itself, with truth `0b10`.
Cuts sort by size and then by ascending leaf IDs.

The low `2^n` bits of `Cut::truth` encode the positive root function of
`n` independent leaves. Row `i` assigns bit `j` of `i` to leaf `j`.
For leaves `[a, b]`, the function `a & !b` has truth `0b0010`.
An inverted use of a root requires complementing only the active rows.
An AND of four positive leaves has truth `0x8000`. A future rewrite
must account for existing sharing when evaluating replacement cost.

Run `cargo test --release --locked -p passes --test balance --test aig -- --nocapture`
to reproduce the structural checks, truth-table comparisons and fixture proofs.

## Cut rewriting and SAT sweeping (M5.7–M5.8)

```rust
use passes::aig::{balance, rewrite, sweep, SweepVerdict};

let (balanced, _) = balance(&graph)?;
let (rewritten, r) = rewrite(&balanced)?;
let (swept, s) = sweep(&rewritten)?;
for check in &s.checks {
    if let SweepVerdict::Rejected { assignment } = &check.verdict {
        println!("{:?} differs from {:?} on {:?}", check.node, check.representative, assignment);
    }
}
```

[Rewriting](src/aig/rewrite.rs) uses the four-leaf cuts above. It builds
a deterministic dictionary of expressions costing at most four ANDs,
including constants and both phases of each operand. For each root, working
backward through the graph, it tries cuts with known implementations.
A trial removes references to the old logic while retaining every cut leaf.
An AND counts as removable only when its last use disappears. The best
strictly positive saving wins. For example, factoring `a & b | a & c`
saves one AND when both product terms are private. If both also drive
external outputs, factoring would keep both and add new logic.

Each entry in `r.replacements` records the old root, cut, removable
ANDs, expression cost and an UNSAT proof on independent cut leaves.
The bounded tree cost can overestimate the cost after structural sharing.
This is one greedy traversal. It can miss savings from larger expressions,
existing shared logic or a different order of choices.

[Sweeping](src/aig/sweep.rs) simulates 64 deterministic patterns packed
into one word per node, including arbitrary register Qs. Above 64 inputs,
it also toggles inputs against uniform and opposite-half backgrounds in
both polarities. Each additional simulation handles 32 positions. Positions
1024 apart share toggles to cap the extra work at 64 graph traversals.
The extra fingerprint only splits simulation classes. A collision can
leave extra SAT work. A signature and
its complement share a class. Each candidate compares a positive AND
node with a possibly inverted earlier representative. A pair miter must
return UNSAT before recording a merge. A SAT assignment must replay on
both cones and the original graph. It splits the class for subsequent
candidates. `s.checks` retains both types of evidence. The assignment
order is `rewritten.inputs`. Local `proof_stats.sources` counts only the
inputs reachable from either candidate root, including arbitrary Qs.
Omitted positions receive false before original-graph replay. The final
proof retains the full boundary. Source nodes and state identities remain
independent. The number of merges can differ from the change in AND
count because rebuilding also simplifies gates and prunes dead fanins.

Both passes return a new graph, before/after statistics, an old-node
to final-literal mapping and a separate whole-graph proof. A missing
mapping denotes a pruned intermediate. Use `rewrite_with_limits` or
`sweep_with_limits` to set the budget for each SAT query. Any validation,
replay or solver error blocks the entire result, including prior local
successes. A timeout or unknown cannot authorize a merge.

Run `cargo test --release --locked -p passes --test rewrite_sweep --test aig -- --nocapture`
for local cases and the full fixture pipeline. The release build speeds
up the multiplier proofs substantially. See the [measured results](../../../docs/synth-rs/RESUME.md).

## Cut matching (M6.4)

Build `passes::techmap::CutMatcher::new(&library)` once. For each
`passes::aig::Cut` from `enumerate_cuts`, call `matcher.match_cut(cut)`.
Each match gives the cell, selected output name, required output inversion,
and named input literals in pin order. A negative literal requests the
complemented leaf. The cover must account for every polarity and connect
every output of a multi-output cell. Skip a node's own unit cut when
considering covers of that node.

The index uses (input count, truth bits) as key. For each combinational
output with n ≤ 4 inputs it tries n! pin permutations, 2ⁿ input polarities
and two output polarities. Each entry is computed over every row, with
leaf zero changing fastest. Zero-input ties work with empty cuts.
Sequential cells and cells wider than the cut limit are excluded. Pin
bindings are bijective. Tied or repeated inputs are outside this matcher.
A legal cut with no match yields an empty vector, allowing another cut at
the same node to succeed. Malformed cuts produce `E_MAP`.

For example, the positive AIG root in the [mux test](tests/techmap.rs)
computes the complement of `s ? y : !x`. One match binds MUX2 pins A to
`!x`, B to `y`, S to `s`, and requests output inversion. The test also
queries all 65,814 truth tables of arity zero through four and replays
the 1,292 distinct bindings for the educational cells plus a four-input
test cell. Run `cargo test --locked -p passes --test techmap`.

## Combinational covering (M6.5–M6.6)

Call `passes::techmap::cover_aig(&graph, &library, k)` with k from 1 to 4.
The returned `CombinationalCover` contains a structurally validated mapped
slice, materialized literal-to-bit bindings, area, a pruning flag and
UNSAT proof statistics. Its packed `sources` port follows graph input order,
including Qs. Its `roots` port follows `Aig::roots()` order, including D,
enable and reset. Empty groups are omitted. Only selected nodes need wires.
Register cells, clock-only inputs and original port groups belong to the
next stage. The CLI does not expose the slice as a mapped design.

### How the search charges shared logic

1. Walk the AIG forwards. Skip self cuts. For each polarity, keep the
   cheapest direct cell per set of required leaf literals. A complemented
   match supplies the negative phase directly. A real unary inverter can
   supply the other phase. An intermediate without a feasible match can
   disappear inside a larger cut.
2. Start with the set of demanded root literals. Visit nodes backwards,
   replacing each demand with the chosen gate's inputs. Two consumers
   requesting the same literal add a single demand. When both phases are
   needed, compare two direct gates with one direct gate plus one inverter.
   Positive inputs are free. Node zero uses one actual zero-input tie per
   requested value. Missing required cells produce `E_MAP`.
3. Merge identical remaining demand sets by lowest area, then instance
   count. For example, with AND2 area 1.25 and AND3 area 2, separate
   covers of abc and abd cost 4. A shared ab and two AND2s cost 3.75.
   The [oracle test](tests/cover.rs) enumerates all subsets of five
   possible gates for seven root combinations and six area choices.
4. To bound search, retain up to 256 states per step on graphs with at
   most 16 nodes including inputs and constant, and eight otherwise.
   Rank by accumulated area plus estimated remaining tree area. Shared
   dependencies can make this estimate too high. `pruned` records whether
   any states were discarded. Large covers have no optimality guarantee.
5. Follow backpointers to build named instances in producer order. Wire
   every output. Identical cells with identical input bindings share one
   instance, even across different output pins. This final reuse is
   opportunistic. The search prices each selected output separately.
   Report area from the validated physical instance list.

The proof expands each actual cell table through its named pins into AIG
multiplexers, then compares the reconstructed roots with the input graph
using the M5 SAT miter. A wrong connection can pass structural checks
and still produce a counterexample. `cover_aig_with_limits` accepts SAT
budgets. Both SAT and UNKNOWN fail without returning a cover. This check
preserves the existing FF boundary. The full mapping pass independently verifies the
completed design including the selected register models against the bit IR.

At 65,536 combined bit wires, graph and mapped comparisons first lift the
whole disagreement circuit into a shared AIG. A second verified lift
[normalizes two-input functions](src/aig/reduce.rs), including alternate
XOR decompositions. Both lifts and the final SAT query share the original
search limits. Any witness must still replay on the original operands.
The [Ibex regression](../../benchmarks/r31/README.md#r43-mapped-core-proof)
exercises both the cover proof and an explicit mapped recheck.

```sh
cargo test --release --locked -p passes --test cover -- --nocapture
cargo test --locked -p passes --lib techmap
```

## Untimed sequential cut recovery

When the beam drops alternatives, the full untimed sequential mapper
revisits the retained cut matches in reverse and forward node order.
It counts references per literal, including all FF sinks and outputs.
Removing the last user refunds a driver and recursively releases its
inputs. The first new user pays the same costs. Each trial restores
those counts before testing the next match. A same-node inverter may
only consume a directly driven phase or a primary source.

The search stops starting trials after 256 reference visits per AIG
node in aggregate, finishing any edit in progress. Both the original
and replacement go through slice and assembled mapping proofs.
`TechMapStats::before_recovery` records the previous area and depth
only when a smaller cover wins without increasing depth. See the
[P14 paired measurements](../../benchmarks/CUT_RECOVERY.md).

## Register mapping and mapped SAT (M6.7–M6.8)

`passes::techmap(&bits, &graph, &library)` returns a `MappedNetlist` and
`TechMapStats` only after both the cover and final mapped proof succeed.
The default cut size is four. Use `TechMapPass { k }.run_with_limits(...)`
to specify the cut size and per-query solver budgets. Inputs are immutable.
Supply the validated bit design that owns the graph's port and DFF identities.
The graph may have undergone balancing, rewriting and sweeping.

### Register selection

The [mapper](src/techmap/sequential.rs) requires identical edge, enable
presence, and reset presence, kind, polarity and value. It estimates each
feasible option's cost as FF area plus the tree cost of its enable pin.
Ties prefer lower FF area, then library order. This local estimate may
miss sharing across FFs. Reported area sums actual instances after covering.

The bit enable function is active high. A low-active library pin needs
the complement of that function. For example, `controls` loads on `!hold`,
so the low-active H pin connects directly to `hold`. If an inversion
is needed, covering must find a real implementation. An incompatible
library returns `E_MAP`. The educational library deliberately serves as a
negative case for the enabled active-low asynchronous resets in `bank`.

Each FF instance reserves its bit DFF's numeric cell ID. Combinational
instances use the remaining IDs. Port declaration order, names, direction
and LSB-first grouping come from the bit layout. The mapper restores
clock-only ports and uses a single net for any clock also used as data.
Multiple outputs can load the same driver.

### Timing-driven rematching

`TechMapPass::run_timed` starts from the area cover and requires an
analyzable baseline with at least one check and no missing constraints.

If the initial analysis encounters a library error, [load repair](src/techmap/load.rs)
checks single-output combinational drivers in reverse dependency order.
It totals output loads and physical sink capacitances separately for rise
and fall. A stronger cell's input load therefore reaches upstream drivers.
Above the delay or transition table limits, it tries the smallest-area
compatible cell with the same ordered pins and truth table. If none fits,
it tries a single identity buffer at the output, preserving all port aliases.
It does not build buffer trees or retry other choices after full analysis
rejects a proposal. The complete proposal must pass timing analysis and
the requested area and depth limits. Both equivalence checks include new
wires and instances. The CLI reports the initial repair count separately
from subsequent timing and recovery moves.

The [search](src/techmap/timing.rs) walks the worst path from the
endpoint toward the source. It evaluates single-output combinational
matches with real, uninverted wires. Alternatives include equivalent
drive strengths and pin assignments, absorption of a private producer,
and input exchanges across two binary gates when the combined truth
table is invariant. The intermediate bit must have one sink and no
output aliases. FF bindings and multi-output cells remain fixed.

The [incremental scorer](../techlib/src/sta/incremental.rs) screens
single-output replacements and private producer absorption on fully
constrained designs with only rising-edge launches. It stops propagation
at D inputs. If a load changes at a launch or setup check it defers to full
analysis. It recomputes pin capacitances in
the same order as the full analysis, including repeated connections and
aliased output loads. It propagates changes in arrival or slew through
all affected fanouts, including sibling paths. Output deadlines are
fixed for these trials. A local score includes every endpoint and uses
the original instance order for floating-point area summation.

Every potential winner gets full timing analysis before it can replace
the incumbent. Rotations, falling-edge launches and unsupported changes
use full analysis directly. Set `SYNTH_RS_CHECK_INCREMENTAL=1` to
rebuild even rejected trials and compare all predictions with full
analysis. Any disagreement stops the search. The CLI reports how many
trials were screened and how many full analyses were avoided. See
[original measurements](../../benchmarks/INCREMENTAL.md) and the
[R71 parallel trial comparison](../../benchmarks/r71/README.md).

Unavailable library timing on a replacement disqualifies that trial.
The search orders endpoint slack vectors worst first to make progress
on tied paths. The timing phase keeps only a better worst slack or equal worst
slack at lower area. A checkpoint preserves the incumbent if improvements
on some tied paths fail to improve the overall result. The first timing batch allows 128 trials. If it exhausts the budget
and improves worst slack to within 10% of the clock period while still
missing setup, the next batch focuses on the largest arc delays along
the worst path. Each additional 128 trials requires continued improvement
within that window. The timing phase has a hard limit of 1,024 trials.
The timing statistics report truncation and unavailable trials. See
the [adaptive search measurements](../../benchmarks/ADAPTIVE.md).

`TimingGoal` limits trial area and depth. The baseline stays available
for comparison, so callers must check the returned cover against hard
limits. With `meet_only`, a feasible baseline skips timing repair and
the cheapest closing move wins when several moves meet setup.

`TimingGoal::recover_area` enables a second phase with an initial budget of
128 single-edit trials. It scans all combinational gates for cheaper single-output
replacements, including pin permutations and merges with private
producers. It ranks legal trials by total area, then by slack. Each
accepted move must strictly reduce area. For each endpoint and pair
of launch and capture phases, the new slack must be at least the
smaller of zero and its previous slack. Thus no new violation can hide
behind a different critical path. When a merge prevents a return to
a cheaper feasible starting cover, that original cover remains available.

If the single-edit budget truncates a scan and setup is met, the mapper
visits gates in topological order and collects at most 128 disjoint edits.
It picks the largest local saving per root, resolving ties by match order.
Each group gets full timing analysis against the latest accepted cover.
On failure the mapper tries each half separately, up to five splits along
any branch (63 group trials at most). Groups must satisfy the same slack,
area and depth checks. This bounded search can miss legal substitutions.

After single-edit and optional grouped recovery, a timing-clean design
gets one [polarity rewrite pass](src/techmap/timing/phase.rs). It scans
backward for gates whose only sink is an inverter. To implement the
complemented output, the mapper tries complementing every input.
It bypasses existing input inverters, removing only private ones. For
other inputs it requires a complementary producer and compatible
replacements for every affected sink. Externally observed signals keep
their polarity. The matcher uses Liberty truth tables and named pins.
It excludes sequential and multi-output replacements.

Only strictly cheaper combinations enter a group. The pass bounds
fanout per changed producer and the number of disjoint rewrites at 128
each. The same five-level split limit applies, allowing at most 63 extra
full analyses. The CLI reports these trials and accepted rewrites as a
subset of area recovery. See [P8 results](../../benchmarks/PHASE.md).

The CLI reports recovery trials, changes and before/after area separately.
A group counts as one trial and each committed substitution as one change.
Truncation still records that the single-edit scan hit its budget.
Timing search totals include both phases.

Under either objective the final cover is checked against the AIG and the
mapped design against the bit reference. See the
[measured tradeoffs](../../benchmarks/TIMING_MAP.md).

### Independent comparison

Call `passes::techmap::require_mapped_equivalent(&bits, &mapped, &library, limits)`
to rerun the [proof](src/techmap/verify.rs). It requires no source AIG or
cover history. It validates connectivity, reconstructs functions in output
dependency order, and binds state by FF instance ID. The M4 boundary
checks clock identity, edge and control metadata. The SAT miter compares
every external output and each D, effective enable and reset signal for
arbitrary input and current-state values. This proves one-step equivalence
with fixed state correspondence. No initial-state assumption is required.

SAT witnesses are also replayed by indexing library truth tables directly.
A mismatch returns `E_EQUIV`. Budget exhaustion returns `E_LIMIT`.
The proof ends at the mapped IR. Structural Verilog emission and its
independent behavioral simulation are later steps.

```sh
cargo test --release --locked -p passes --test mapped -- --nocapture
```

## Sequential proofs (M7)

[Sequential passes](src/sequential/mod.rs) use the existing SAT limits.
`normalize_ff` returns the transformed bits, extraction count and
effective-transition proof. `extract_enables(net, limits, true)` also
handles an AND or OR around a feedback mux. It leaves other users of
the mux intact and enables a load whenever the gate forces the result.
See [P13](../../benchmarks/ENABLES.md) for equations and mapping results.
`extract_fsm` reports ordered state bits,
reset code and next-state/output cones. `recode_one_hot` returns an
inductively checked design and state correspondence. The CLI additionally
runs `check_trace` from reset. A trace witness records initial state,
non-clock input frames and the first mismatch by zero-based frame and
edge phase. See [M7](../../../docs/synth-rs/M7.md) for restrictions,
proof obligations and reproduction commands.

## Reset qualification (M14)

[Startup induction](src/sequential/reset.rs) checks a private bitblast
against the word design and builds paired combinational comparisons with
shared inputs. The base uses independent state at the first reset edge.
Observation and step generate all related pairs. A successful relation
requires three UNSAT results. A SAT result can refute a candidate relation
even when all observable outputs agree. A separate post-reset query
checks for an actual output mismatch on failure.

[Control lowering](src/sequential/normalize.rs) makes synchronous
reset-over-enable priority explicit in D logic. Its proof compares all
outputs and effective loads independently of the first-edge assumption.
It excludes asynchronous events. The [M14 report](../../../docs/synth-rs/M14.md)
describes the supported guards, proof limits and independent checks.

# Design decisions through M14

[Resume guide](RESUME.md) · [M3 completion](M3_REMAINING.md) · [Curriculum](CURRICULUM.md) · [IR contract](IR_SPEC.md)

This record consolidates the project brief, milestone discussions, reviews
and the state of the code on 2026-12-26. It distinguishes user direction,
project contracts, implemented choices and proposals. Examples illustrate
the decisions. The detailed grammar, IR tables and test fixtures remain
authoritative for exact syntax, field names and behavior.

## 1. Product direction and learning goals

**User direction.** Build an RTL synthesizer from scratch in Rust, targeting
ASIC standard cells and a defined subset of SystemVerilog. The user
clarified the initial tape-out idea and chose a learning and teaching
project. The goal is to understand synthesis well enough to direct an AI
to implement future features. Scaffold and explain each milestone, make
the evidence reproducible and give research context. The user does not
need to write the implementation by hand.

**What that choice changes.** Keep a realistic synthesis architecture and
strict correctness boundaries. A successful simulation does not qualify
a design for tape-out. Keep physical design, signoff, DFT, CDC, power
intent and production release outside the current claims. No process node,
PDK, production Liberty file, target frequency or area goal has been selected.
The tool survey motivated the project. Yosys/RTLIL, ABC, CIRCT, modern
SV frontends and OpenROAD are comparison points for architecture and later
research. The current compiler runs its own Rust passes. Icarus is the
external behavioral reference. See [curriculum §§3–4 and 8](CURRICULUM.md)
for the landscape and reading list.

**Research emphasis.** Early milestones establish trusted semantics.
M0 makes a run reproducible, M1 preserves what was written and M2 resolves
what hardware it means. Mature parser techniques leave plenty of difficult
correctness cases in context sizing, hierarchy and state inference. Later
experiments can vary adder topology, arithmetic recognition, logic sharing,
rewriting and technology mapping against the same tests. Measure cost and
behavior independently. A smaller network can have worse depth or timing.

## 2. Architecture and boundaries

An intermediate representation (IR) is the typed data one compiler stage
hands to another. Lowering makes more implementation choices explicit.
A directed acyclic graph (DAG) orders computations from sources to users.
A sequential design can contain feedback. Cutting at register Q outputs
leaves a combinational DAG. Register D and control inputs remain observable.

| Representation | Question it answers | Decision |
|---|---|---|
| AST | What syntax did the user write? | Preserve spans, literals, order and unresolved expressions. |
| Word netlist | What hardware does that syntax describe? | Flat typed buses, explicit conversions, operators, muxes and DFFs. |
| Bit netlist | Which one-bit operations implement it? | Primitive gates, explicit constant drivers, grouped ports and individual DFFs. |
| AIG, M5 | How can Boolean structure be rewritten? | Two-input AND nodes and complemented edges. |
| Mapped netlist, M6 | Which library cells implement the function? | Named cell instances, pins and library models. |

**Why retain both word and bit views?** A multiplier carries useful information
about operands, widths and arithmetic intent. Lowering immediately to gates
would force later arithmetic optimizers to rediscover it. Keep the word
netlist intact while deriving a separate bit representation. This permits
word-level research later and local Boolean simplifications now. The Yosys
discussion was an analogy. This project uses distinct Rust types and
validators for the layers.

**Repository choice.** M0 developed the curriculum/contract and executable
scaffold in parallel. Both directories moved together to the dedicated
`zevtuk/synth-rs` repository. Use its nested [Cargo manifest](../../synth-rs/Cargo.toml).
The earlier parent project's scripts, release rules and agent settings
are separate. No Orca configuration changes are needed to develop here.

### Ownership and navigation

Paths below start in [the workspace's crates directory](../../synth-rs/crates).

| Crate | Implementation and boundary |
|---|---|
| `sv-frontend` | `src/{span,diagnostic,token,lexer,ast}.rs`, `src/parser/`. Syntax and subset diagnostics only. |
| `ir` | `word.rs`, `builder.rs`, `validate.rs`, `bit.rs`, `bit_builder.rs`, `bit_validate.rs`, `aig.rs`, `aig_builder.rs`, `aig_validate.rs`, `mapped.rs`, `diagnostic.rs`, `topology.rs` under `src/`. Shared types and validators independent of the parser. |
| `elaborate` | `src/{scope,constant,width,expr,lower,comb,sequential,hierarchy}.rs`. Connects AST to word IR. Uses `num-bigint` and `num-traits`. |
| `passes` | `src/bitblast/`, `src/aig/`, `src/equiv/`, `const_prop.rs`, `dce.rs`, `hashing.rs`, `stats.rs`, `techmap.rs`, `techmap/` under `src/`. Production dependencies are `ir` and `techlib`. Frontend and elaboration are test dependencies. |
| `emit` | `src/lib.rs`, `src/bit.rs`, `src/aig.rs` and `src/mapped.rs` render validated IR. Mapped rendering also uses `techlib`. |
| `cli` | Cargo package `synth-rs-cli`, binary `synth-rs`, script and file orchestration in `src/main.rs`, `src/aig.rs` and `src/mapped.rs`. |
| `techlib` | Validated Liberty cell models, mapped connectivity, SDC binding, timing graph and setup analysis. |

The original brainstorming mentioned arena libraries, clap, serde, mutable
passes and external SAT engines. Those were options. Current code uses typed
numeric IDs, vectors and ordered maps/sets, a small handwritten CLI and pure
passes on borrowed input. No JSON/BLIF round trip is implemented. The
curriculum puts the SAT engine in `passes`. Keep the seven-crate
layout unless deliberately revisited.

## 3. M0 and M1 outcomes

**M0.** The first executable loaded one source file, tracked script state,
reported source statistics and wrote the exact source bytes. That temporary
identity check established file and simulation plumbing. M2 replaced the
passthrough under IR_SPEC §9.4. Old examples referring to `m0_netlist.sv`
and M0-only documentation describe history. The AND-gate bench remains a
regression.

**M1.1–2.** Simple handwritten lexer with borrowed token text. Half-open
byte offsets and one-based line and byte column travel with diagnostics.
Keep literal spelling and bases until width analysis. Fail explicitly on
unknown syntax, X/Z and don't-care values. The limited timescale directive
supports the smoke example. No general preprocessor.

**M1.3–4.** Borrowed, spanned syntax tree and recursive-descent parser with
binding powers for expressions. Keep parentheses, operator locations and
unresolved names. Parse an entire input at each public entry point. This
keeps diagnostics local and avoids a parser generator dependency.

**M1.5–6.** Parse blocking and nonblocking assignments, begin/end, if/else,
plain case, ANSI ports, packed ranges, declarations, parameters,
continuous assignments, `always_comb` and `always_ff`. An incomplete branch
remains visible to elaboration. Syntax acceptance alone cannot certify
that a process is synthesizable.

**M1.7–8.** Retain generate branches, loop syntax, instance parameter and
port bindings. Named and ordered binding are supported separately. Check
positive fixtures against Icarus and require specific failures for the
negative corpus. Expression and statement nesting are each limited to 64,
generate nesting to 16. See the [complete grammar and exclusions](../../synth-rs/crates/sv-frontend/SUBSET.md).
Examples of exclusions include macros, implicit wildcard connections,
unpacked arrays, general procedural loops, delays, division and remainder.

## 4. M2 outcomes

### M2.1–2 · Word IR and validation

`WordBuilder` constructs one flattened module. A successful finish yields
a validated `WordNetlist`. Revalidate after edits. Each signal has a
positive width, explicit signedness and a stable ID. One whole signal has
one driver. Inputs are external drivers. An output consumes a driven net.
No implicit tie-offs. IDs can be sparse and display names never determine
connectivity. A cell's repeated operand contributes a single graph dependency.

### M2.3–4 · Scope, constants, widths and signs

Resolve compilation-unit and module symbols, parameters, localparams,
declared ranges, genvars and instance names. Evaluate overrides in the
parent and defaults and types in the child. Reject duplicates and cycles.
An explicit dependency order avoids recursive walks through long chains.
Narrowed parameters record width changes in `Scope::truncations`.

Compute natural types first, then propagate context into operands as
required. Use arbitrary-precision arithmetic and wrap at the resolved
width. For example, `4'hF + 4'h1` wraps to zero in a four-bit context
and yields `5'b10000` in a five-bit assignment. Concatenation members,
shift amounts and selectors keep their own sizing rules. Comparisons
require a shared operand type. Unsized integers use 32 bits. Plain decimal
is signed. Unbased fill literals take the destination context. The current
packed width ceiling is 65,536 bits. Bounds and constant indices must
fit signed 64 bits.

### M2.5–6 · Combinational semantics

- Resolve width and sign changes into concrete IR. Constant subexpressions
  fold early. A same-width sign reinterpretation uses OR with identical
  operands because a word copy must preserve type. Bit simplification can
  later remove this redundancy.
- Normalize packed ranges and dynamic reads to offsets, shifts and slices.
  A possible out-of-range read would require an X value. Reject unproven
  bounds with `E_WIDTH`, even if a guard might make an access safe.
- **Partial-write decision.** M1 can parse some generated bit writes.
  M2 keeps strict whole-signal ownership. Whole signals, full-width selects
  and concatenations of distinct complete signals are supported. Partial
  drivers remain outside the current lowering contract.
- Track blocking assignments in order. Merge branches through muxes.
  Plain case has first-match priority, constant patterns and a requirement
  for proven coverage in the absence of default. A read before coverage
  or missing assignment path is an inferred latch error.

### M2.7–8 · State and hierarchy

- **Async reset decision.** The initial one-event syntax conflicted with
  the reset acceptance tests. The frontend and IR contract were extended
  together to admit the restricted second edge, for example
  `always_ff @(posedge clk or negedge rst_n)`. The leading reset guard must
  match the event polarity and assign constants to all affected registers.
  No arbitrary sensitivity lists or generated clocks.
- Each nonblocking target reads pre-edge state. Later writes win. Missing
  writes mean hold. A leading constant reset arm with normal else on a
  clock-only process can infer synchronous reset. Other conditionals lower
  to data/enable logic. Reset takes priority over active-high enable.
  Unreset registers have unspecified initial state. Clocks and asynchronous
  resets must be direct inputs. Synchronous reset logic may be derived.
- Select a top explicitly for multi-module files. Resolve parameters,
  unroll constant generate constructs, specialize instances and flatten
  hierarchy deterministically. Child ports require complete binding.
  Recursion fails. Expansion is capped at 32 nested blocks/instances and
  16,384 total expansions. Generate loops use signed 32-bit genvars and
  guard against repeats and overflow.

See [elaboration details](../../synth-rs/crates/elaborate/README.md) and
[tests and fixtures](../../synth-rs/crates/elaborate/tests).

### M2.9–10 · Emission, CLI and evidence

`read_verilog` loads one file. `synth` parses and validates the sole module,
or `synth -top <name>` selects a top. `stat` can report source statistics
before synthesis and word counts afterward. `write_verilog` requires
successful synthesis. Split commands at semicolons and arguments on
whitespace. No quoting, expansion or paths with spaces. Exit status 0
indicates success, 1 a command failure and 2 CLI usage failure.

Word simulation output is explicitly labeled unmapped. Emit escaped public
identifiers, deterministic collision-free internals, sized constants, signed
declarations, continuous assignments and clocked nonblocking processes.
Preserve port order, widths, bit significance and control semantics.
Validate before rendering. Write a sibling temporary file and rename on
success. No parent creation. Stop on the first script failure. Earlier
successful commands remain effective. A failed write must leave a previous
target intact. The strict structural library-cell output requirements
apply to future mapped emission. See [CLI regression tests](../../synth-rs/crates/cli/tests/pipeline.rs).

## 5. M3 outcomes

### M3.1–2 · Bit IR, builder and ordering

`BitNetlist` implements the v0.1 catalogue of 12 primitive kinds, including
explicit constants, buffers, NOT, six two-input gate types, mux and DFF.
Ports contain nonempty LSB-first bit groups. Multiple output loads may
reference the same driven bit, including a direct input. Port names must
be unique. Inputs cannot have additional drivers.

Use `BitBuilder` to append in arbitrary order. Finish sorts combinational
cells by dependency, followed by DFFs in ID order, without renumbering.
`topological_order()` checks everything except stored order. `validate()`
also checks stored combinational order and permits DFFs anywhere. The
shared iterative Kahn traversal breaks ties by lowest ready cell ID,
handles deep chains and reports a real cycle member. A misplaced acyclic
cell yields `E_BIT`, a loop yields `E_LOOP`. Keep this distinction.
After DCE, **IDs are not vector indices**.

### M3.3–4 · Structural and arithmetic lowering

Allocate distinct bits for each word signal before visiting cells. Use ID
order for reproducible construction. Preserve ports and origin metadata.
MSB-first constants are reversed onto LSB-first nets. Concatenation parts
are listed most significant first. Buffers represent copies, slices and
connections. Reductions pair neighbors in balanced trees with final
inversion when needed. One-bit widths receive explicit handling.

Ripple-carry addition, inverted B plus carry-in for subtraction, and
shift-and-add multiplication give a simple baseline. Commit the lowest
product bit at each row and retain the upper suffix. Drop overflow beyond
W bits. Negation preserves bits through the lowest set bit and flips the
higher bits. All arithmetic wraps modulo 2^W. Signed extension has already
been made explicit. The default `BitLowerPass` budget is 1,000,000 bits
including intermediates, configurable through `max_bits`. This bounds
quadratic multiplier growth and reports `E_LIMIT` without partial output.

### M3.5–6 · Comparison, shifting and state

XOR differences plus a reduction implement equality. For ordering the
highest differing bit decides. The implementation walks low to high so a
more significant difference overrides previous results. Reverse priority
on the signed MSB. Variable shifts use power-of-two mux stages. Interpret
the amount as unsigned even for a signed amount signal. OR-reduce the high
amount bits, handling widths beyond the host integer. For amounts at least
the data width, use zero fill or arithmetic sign fill, including widths
that are not powers of two.

Split each word DFF into W one-bit DFFs. Share clock, edge, reset source,
kind, polarity and optional enable. Reverse the reset literal's MSB-first
digits onto Q bits. Preserve D/Q correspondence and feedback. All current
word primitives have lowering paths.

### M3.7–8 · First optimization passes

`passes::const_prop` computes constants and resolved buffer aliases in
topological order. It simplifies binary identities, repeated operands and
muxes including equal arms and known selectors. It bypasses buffers on
combinational paths, preserves destination IDs and provenance, and leaves
DFF records intact. A register with constant D or enable still has unknown
initial Q. Rewrites can create unused logic.

`passes::dce` seeds all ports, every Q and every DFF input pin before a
reverse walk. This includes D, clock, reset and enable, even for registers
with no visible fanout. Retain live cells and bits in order with original
IDs. No state removal, retiming or inferred power-up assumptions.

`passes::bitblast` returns a bit network plus `BitLowerStats`. The two
cleanup passes use `stats::run_pass` internally and return a new network
plus `PassStats`. Validate input and output. Track cells, bits, registers,
depth and changes. No hidden I/O or mutation of the supplied netlist.
M4.9 added mandatory proof before returning the result. See the
[pass guide](../../synth-rs/crates/passes/README.md) and
[tests](../../synth-rs/crates/passes/tests).

### M3.9–10 · Sharing and simulation

Use the first matching combinational driver in the validated list.
Hash tables serve only for lookup. Full keys compare the primitive variant
and resolved input IDs, canonicalizing commutative pairs. This makes
sharing propagate through multiple levels in one traversal. There is no
Boolean rewriting or implicit DCE. Redirect output loads and register
inputs after the walk because registers may precede their drivers.
Keep each Q independent even when two registers have identical inputs.
For M4, match ports by position and name and registers by stable identity.
A D pin can now reference a different bit with the same function.

The CLI retains words so bit experiments can restart. A new successful
synthesis invalidates the previous bit result and its statistics.
Both simulation emitters share clocked-process rendering. Bit emission
references input pins directly and drives output positions separately so
aliases never create additional drivers. The harness checks the emission
mode and runs one bench per design on all four representations.

## 6. M4.1–2 · Boundary correspondence and executable miter

The [comparison module](../../synth-rs/crates/passes/src/equiv/mod.rs)
uses the name `passes::equiv` from IR_SPEC §9.3. For passes preserving the
M3 interface, match ports in order with identical names, directions and
widths. Match each DFF by stable cell ID. The two designs have separate
bit namespaces. Require corresponding clock inputs, identical edges,
the same control presence and identical reset kind, polarity and value.
Reject mismatched interfaces before building a circuit. Arbitrary state
renaming requires a future explicit mapping.

Each primary input pair and each Q pair becomes one shared miter input.
Each output position and each D, enable and reset pin contributes an XOR.
Even a register invisible at the ports has observable input functions.
A balanced OR tree combines the differences. The empty OR is false when
both validated designs have no observables. Use ordinary bit IR for this
combinational circuit so the validator and encoder can consume it.

A second path evaluates the two original designs for the same assignment
and reports every differing observable. It shares primitive evaluation
with the miter evaluator but bypasses copying, remapping and comparison
gates. The test simulator supplies an independent check. Sample agreement
has no effect on pass proof status. M4.1–2 offer no SAT verdict.

### M4.3–4 · Tseitin encoding and exhaustive checks

[CNF](../../synth-rs/crates/passes/src/equiv/cnf.rs) assigns a typed
variable to each bit, including constants and unused sources. Allocate in
ascending ID order to avoid sparse arrays. Keep the input projection in
port order so a model can be replayed. Normalize repeated literals and
discard tautological clauses within each gate. Preserve empty clauses,
which are always false. A formula with no clauses is true.

The [encoder](../../synth-rs/crates/passes/src/equiv/encode.rs) constrains
each driver in both directions. For example, `y = a & b` contributes
`(!y | a) & (!y | b) & (y | !a | !b)`. The first two clauses require
both inputs when y is true. The third forces y high when both inputs
are true. Together they give exactly one legal y for each input pair.
Inverting literals reuses these clauses for NAND, OR and NOR. Guarded
equalities encode the mux. Each gate contributes at most four clauses
of at most three literals each.

Keep the unasserted circuit relation available for testing. Use
`Miter::disagreement_cnf()` to add the positive root unit clause for
a search. A complete satisfying model can be checked and projected
back to inputs and state. Replay on the original designs remains
essential because a model check alone cannot detect a miswired miter.

### M4.5–6 · Decision levels and watched literals

The [SAT module](../../synth-rs/crates/passes/src/equiv/sat/mod.rs)
borrows immutable CNF. The trail records true literals in the order in
which the solver assigned them. Root units and their consequences stay
at level zero. Each decision creates one level. Every forced assignment
records the clause that was unit at that point, so conflict analysis can
later walk the implications backward. The initial branching rule chooses
the lowest free variable and tries false first for reproducible traces.

A clause such as `a | b | c` can initially watch a and b. If a becomes
false, move its watch to c when c is available. If c is already false,
b must be true. If b is also false, report the conflicting clause.
[Propagation](../../synth-rs/crates/passes/src/equiv/sat/propagate.rs)
uses an index into the trail as a queue and visits just the clauses
watching a newly false literal. Unit and empty clauses are handled at
initialization. Each decision begins after the preceding level has been
fully propagated. Undo restores that prefix. Watches can stay where they
moved because undo only frees variables. Keep unvisited entries when a
conflict interrupts a watch list scan.

A branch conflict rules out the current prefix. Inferring UNSAT from
one failed decision would be unsound. The tests explore both branches
on tiny formulas. The production API leaves the next action to the
caller at this level.

### M4.7–8 · Conflict learning, search and replay

[First-UIP analysis](../../synth-rs/crates/passes/src/equiv/sat/analyze.rs)
walks the trail backward, resolving the false clause against the reasons
of its most recent implications. Stop when one literal remains at the
current level. Its variable is the first unique implication point.
Jump back to the highest other level in the clause, or zero for a unit.
The remaining literal is then forced. For example, if decisions at
levels 1 and 3 cause the conflict and level 2 is irrelevant, a learned
clause can jump directly to 1. The tests exercise a UIP that is itself
an implication. Original clause IDs stay fixed. Learned clauses append
after them. Each new clause watches the asserting literal and the highest
remaining level when a second watch exists.

[Search](../../synth-rs/crates/passes/src/equiv/sat/search.rs) starts
from a fresh root. Every branch reaches a propagation fixed point or
conflict. Only a root conflict yields UNSAT. Check SAT models against
the immutable input formula. The [boundary API](../../synth-rs/crates/passes/src/equiv/check.rs)
also projects the complete model onto primary inputs and Qs, evaluates
the miter and replays both original designs. Errors and budget exhaustion
yield no verdict. Default budgets of 1,000,000 decisions, 100,000 conflicts
and 4,000,000 learned literals are engineering choices for reproducible
runs. There is no wall-clock timer or learned clause deletion.

The ordinary lowest-index order exhausted the learned-literal budget
on the arithmetic datapath. Conflict activity and sampled gate values
also struggled. The [circuit heuristic](../../synth-rs/crates/passes/src/equiv/probe.rs)
uses a local eight-row truth table for each primitive over at most three
distinct inputs. Match by table and candidate fanin identities. Probe
both ways a matching pair might differ, or the opposite of a suspected
constant, followed by decisions on the gates' inputs. Undo temporary
decisions between probes and keep learned clauses. Resume ordinary
branching after the probes. This ordering can expose local contradictions
before branching on the entire multiplier input. Hints never change the
CNF, assume a relationship or authorize a verdict. Generic CNF search
remains available without probing.

The solver is in the trusted computing base. Tests check learned clauses
using independent full-scan reverse unit propagation on small formulas.
There is no external proof certificate.

### M4.9–10 · Mandatory verification and CLI integration

Reusing the production lowerer as the reference would repeat its mistakes.
[Symbolic word evaluation](../../synth-rs/crates/passes/src/equiv/word.rs)
computes vectors in dependency order using the shared bit primitives.
It checks every word signal, including otherwise dead logic that output
comparison alone would miss. For example, the reference accumulates
full-width partial products while production skips unchanged low bits.
The two builders can allocate different cell IDs. Pair Qs by word signal
and bit position for lowering, then by preserved DFF ID across optimizations.

[Pass verification](../../synth-rs/crates/passes/src/stats.rs) requires
UNSAT even when a pass reports zero changes. A replayed witness, an
exhausted budget or a validation error blocks the result. The CLI retains
the original lowering and active design through immutable shared pointers.
This lets `equiv` compare both ends of the optimization chain without
rerunning lowering or storing every intermediate design. The extra query
supplements each local check. `stat` reports the limits used at each step.

The [differential harness](../../synth-rs/scripts/diff_test.sh) requires
all five UNSAT reports and compares Icarus traces. Simulation continues
to exercise source elaboration and emitted Verilog outside the SAT boundary.

## 7. M5.1–2 · AIG representation and construction

The [AIG](../../synth-rs/crates/ir/src/aig.rs) uses dense topological IDs
and a phase bit per literal. Flipping the bit expresses inversion without
allocating a node. Node zero supplies both constants. Input identities
distinguish external bit IDs from register cell IDs. Each Q has one
matching DFF record. A clock is an opaque source bit on that record.
Checking clock provenance against a bit design belongs to the lift.

The [builder](../../synth-rs/crates/ir/src/aig_builder.rs) orders fanins
and interns each literal pair after simplification. For example, swapping
`a` and `!b` in an AND reuses its ID. Changing the phase of just one
fanin generally changes the function and the key. Structural sharing
alone cannot detect all Boolean equivalences.

During construction, simplification may leave intermediate logic unused.
A reverse traversal marks ANDs needed by outputs and the D, enable and
reset pins. Compaction preserves input IDs and the relative order of live
ANDs, so the remapped fanins remain sorted. `finish_with_mapping` exposes
the correspondence for clients holding intermediate literals. The
[validator](../../synth-rs/crates/ir/src/aig_validate.rs) checks the final
graph independently and rejects unreachable nodes in supplied documents.
Pruning here is internal to construction. M5.3–4 checks the complete
lift against the source bit design before publishing a result.

### M5.3–4 · Lifting, simulation and proof

[Bit-to-AIG lifting](../../synth-rs/crates/passes/src/aig/lift.rs) binds
external data and Q inputs before traversing combinational cells. Port
bits used only as clocks remain metadata. When a port bit also feeds
logic, the same external bit supplies the data input. Register pins are
attached after the walk so feedback and sparse IDs need no special order.

The [proof adapter](../../synth-rs/crates/passes/src/aig/verify.rs)
interprets the final graph using only constants, ANDs, explicit inversions
and the recorded register boundary. This lets M4 compare the original
gates directly with the AIG decomposition. Output positions come from
the original ordered port layout. The graph alone does not store bus
grouping. On SAT, evaluate the graph directly on the witness as a
cross-check against the adapter.

The datapath initially exhausted the four-million learned-literal limit.
An XOR and its three-AND decomposition can have different immediate
fanins, so M4's local truth-table hints miss useful pairs. AIG checks now
also simulate 1,024 deterministic patterns on the miter, packed into
sixteen 64-bit words. Matching or opposite signatures suggest decisions
to try a disagreement. They add no clauses or assumptions and authorize
no merges. A 64-pattern trial still exhausted the budget. The larger
sample proved both datapath variants within the existing limits. These
measurements describe these fixtures only.

### M5.5–6 · Associative balancing and four-leaf cuts

[Balancing](../../synth-rs/crates/passes/src/aig/balance.rs) traverses
each maximal AND tree iteratively. Flattening through an inverted edge
would change the function. Flattening through a shared AND could duplicate
logic. Both end the current tree, as does a load at an output or DFF pin.
Combine the shallowest pair first, using literal order to break ties.
Look up each result's actual level because the builder can simplify a
pair or reuse an existing node. The optimization targets AND levels and
makes no timing or global optimality claim.

Graph-to-graph verification pairs inputs by source identity, outputs by
position and registers by cell ID. The reference supplies the common
clock and data port layout. The M4 checker compares all observable
functions and checks metadata. On SAT, both graphs must also reproduce
their respective adapter values. Only UNSAT releases a balanced design.

[Cut analysis](../../synth-rs/crates/passes/src/aig/cuts.rs) enumerates
all inclusion-minimal structural cuts through four leaves. Merge fanin
cuts, discard oversized unions, remove duplicates and supersets, and
retain the unit cut at each nonconstant node. For reconvergent paths a
shared leaf must occupy one variable in the merged table. Project each
assignment back onto the two fanin leaf orders, apply edge polarities and
AND the results. A 16-bit table suffices for every four-leaf function.
Keeping the complete cut set within that bound avoids a ranking heuristic
before M5.7. No logic changes during this analysis.

### M5.7–8 · Cut rewriting and SAT sweeping

[Rewrite](../../synth-rs/crates/passes/src/aig/rewrite.rs) builds a small
dictionary by combining cheaper expressions in order of AND count.
Keys are exact truth tables for one to four independent leaves. Store
the first expression per function, up to four ANDs with free inversion.
This bound keeps the dictionary small and leaves some functions without
a replacement. Traverse in reverse topological order. Reference counts
include output and register loads. Tentatively release fanins and restore
them between trials. Reserve all cut leaves even when some would simplify
away. Accept only positive estimated savings. Compare each replacement
to the original cone with SAT under arbitrary leaf values.

[Sweep](../../synth-rs/crates/passes/src/aig/sweep.rs) groups nodes using
64 packed patterns, orienting each word by its first bit to recognize
opposite phases. Match only against earlier representatives to exclude
cycles. Each candidate needs a fresh SAT comparison. UNSAT authorizes a
substitution. A SAT witness must distinguish both isolated cones and
replay on the original graph. Split the remaining members of the class
on that row. A rejected pair supplies useful evidence and preserves
both functions. Solver errors and unknowns abort the pass.

The [shared rebuild](../../synth-rs/crates/passes/src/aig/rebuild.rs)
translates phases, output positions and DFF functions, compacts the
graph and requires a final UNSAT comparison, even for a no-op. The
local checks and final comparison guard different operations. A correct
replacement can still be connected incorrectly.

The first datapath rewrite passed its local checks but exhausted the
learned-literal budget on the final miter. AIG miter probes now explore
nearby fanins breadth first. If propagation contradicts a proposed pair
disagreement the solver drops that probe. A forced value on an optional
fanin only skips that suggestion. This lets the solver try other nearby
splits. Both the formula and budgets stay unchanged. Miter probes use
1,024 patterns and serve a separate purpose from sweep classification.
The updated search counts are in [the handoff](RESUME.md).

### M5.9–10 · CLI session, emission and acceptance

The [AIG session](../../synth-rs/crates/cli/src/aig.rs) belongs to the
retained bit design. Restarting bitblast or synthesis discards it only
on success. Repeating `aig` starts over from the current bits. A bit
optimization during graph mode would silently ignore graph edits, so
the caller must explicitly restart. Keep compact per-pass statistics
in the CLI. The library reports retain individual candidate evidence
and node mappings. Local decisions sum across query budgets. The
detailed search counters describe the final query for each stage.

The graph-mode `equiv` query compares the original bitblast to the
active graph. A port shared between clock and data can lose its last
data load during DCE. It then survives solely as clock metadata. The
miter retains the original input on both sides, checks the clock source
and proves all data and control functions. A regression changes D to use
that clock and verifies a separating assignment.

[Direct Verilog emission](../../synth-rs/crates/emit/src/aig.rs) shares
the bit port renderer and existing register processes. It validates the
graph and interface and obtains each expression directly from literals.
The [harness](../../synth-rs/scripts/diff_test.sh) runs Icarus at every
graph stage, preserving the four earlier simulation forms. This tests
the emitter independently from the SAT adapter. Default runs use a
release build because of the arithmetic proof cost. The combined
benchmark exhausts eleven inputs. Separate Rust benchmarks report
structural effects for each type of cone.

## 8. M6.1–2 · Technology library and Liberty subset

The [library model](../../synth-rs/crates/techlib/src/lib.rs) uses the shared
IR diagnostic and register enums. The dependency runs from techlib to ir.
Validation applies equally to programmatic cells and parsed input.
The [reader](../../synth-rs/crates/techlib/README.md) normalizes output
expressions to explicit LSB-first tables. Twelve inputs bound table growth.
Single-bit FF controls follow structural patterns with explicit operand
roles so the mapper can compare edge, enable and reset semantics directly.
At M6, unsupported constructs including timing produced `E_LIB`.

The 24 educational cells include ties, basic gates, compound gates, a mux,
a half adder and nine FF variants. Illustrative areas let later mapping
tests compare covers without choosing a process. The independent Verilog
models check truth tables and FF transitions including off-edge reset.
No mapped design or transformation is produced by library import.

### M6.3–4 · Mapped connectivity and cut matching

[Mapped IR](../../synth-rs/crates/ir/src/mapped.rs) reuses bit identity,
LSB-first port groups and source locations. Named instance connections
exclude supplies. [Validation](../../synth-rs/crates/techlib/src/mapped.rs)
lives with the library to keep ir independent of techlib. It derives area
and orders combinational output bits by functional dependence. FF Qs
break feedback, including on cells that also have combinational outputs.

[Cut matching](../../synth-rs/crates/passes/src/techmap.rs) indexes all
permutations and input/output polarities of combinational outputs up to
four inputs. This fits the existing AIG cut truth representation.
Keep symmetric bindings because a later cover may need a particular
polarity or shared signal. Inversions are explicit obligations. Local
matches leave cell selection, sharing, state correspondence and the
whole-design SAT proof to subsequent steps.

### M6.5–6 · Area-based DAG covering

The [cover search](../../synth-rs/crates/passes/src/techmap/cover.rs)
uses a reverse dynamic program keyed by outstanding literals. Each
consumer requests a phase. Identical requests share a driver and opposite
phases can share a direct driver followed by a paid inverter. Direct
ties are required for each used constant. Tree estimates guide pruning
only. A bounded search keeps larger designs practical and reports
whether pruning occurred. Small root sets are compared with exhaustive
gate subsets. The [pass guide](../../synth-rs/crates/passes/README.md#combinational-covering-m65m66)
documents the bounds and limits of the area objective.

[Materialization](../../synth-rs/crates/passes/src/techmap/materialize.rs)
wires all outputs and coalesces identical cell/input combinations, then
derives area from the validated instances. The slice exposes graph sources
and roots as packed ports. Reconstructing the functions from named pins
and library tables permits an independent SAT check against the AIG.
The slice proof uses the original graph's register metadata.

### M6.7–8 · Register selection and mapped equivalence

[Register selection](../../synth-rs/crates/passes/src/techmap/sequential.rs)
binds one cell per DFF. Preserve the numeric DFF ID as its instance ID
so proof and emission can recover state identity after reordering.
Clocks and asynchronous resets remain direct port signals. Reset metadata
must match exactly. A low-active enable requests the complement of the
graph's active-high enable function. Candidate ranking includes estimated
enable drive cost. Covering accounts for the requested phase and sharing.

[Mapped verification](../../synth-rs/crates/passes/src/techmap/verify.rs)
starts over from the validated mapped document and library. Expand
combinational outputs in dependency order, recover the actual state
controls and restore effective enable polarity. Compare against the bit
netlist with the M4 miter. Replay witnesses with direct table lookup.
Neither SAT nor UNKNOWN returns a transformed document. This is a
one-step proof for arbitrary Qs with fixed correspondence. Simulation
of emitted mapped Verilog remains a separate M6 acceptance check.

### M6.9–10 · CLI, structural output and acceptance

The [mapped session](../../synth-rs/crates/cli/src/mapped.rs) loads an
explicit library and maps the retained AIG. Repeat `techmap [k]` to try a
different cut size. The mapper first proves against the active bit layout.
The CLI's `equiv` checks the completed mapped document against the original
bitblast. The selected library cannot change under a mapped result.
Restarts and failed commands preserve the existing atomic session rules.

The [structural emitter](../../synth-rs/crates/emit/src/mapped.rs) validates
again before rendering. Order wires and instances by ID and pins by name.
Choose the input or first output spelling for a port net. Wire-only
assignments connect other output loads to that same driver. This handles
shared or passthrough ports without adding logic or changing reported area.
Generated names avoid collisions with public identifiers. Cell and pin
names use the same Verilog escaping rules as ports.

The [differential harness](../../synth-rs/scripts/diff_test.sh) adds the
mapped form with independent behavioral models on six fixtures. The bank
continues to exercise the earlier stages and tests an incompatible library
in Rust. The [benchmark](../../synth-rs/crates/passes/tests/benchmarks.rs)
measures mapped area after each AIG stage. Balancing the AND chain lowers
graph depth but increases mapped area. No timing cost or production PDK
is assumed.

## 9. M7 · Sequential logic and small memories

The [approved scope and results](M7.md) fix reset, encoding and collision
semantics. The [sequential passes](../../synth-rs/crates/passes/src/sequential/)
retain DFF identity for feedback normalization. A separate effective-load
proof permits moving the hold mux across the enable boundary. Ordinary
bit passes still compare D and enable independently. Asynchronous assertion
is checked by matching event controls and by simulation between edges.

Treat the whole eligible register bank as a binary state vector. Encoding
all codes avoids a reachability assumption. Exact decoding defines illegal
states at extra area cost. The [CLI](../../synth-rs/crates/cli/src/sequential.rs)
retains the proved state boundary so later AIG and library proofs can use
their existing one-step correspondence. A bounded trace alone cannot
authorize a state change.

The [array elaborator](../../synth-rs/crates/elaborate/src/memory.rs)
builds ordinary word logic plus a typed port and state contract. This
keeps existing emission, optimization and exact FF mapping available.
The [word reference](../../synth-rs/crates/passes/src/equiv/word.rs)
derives reads and writes from that contract independently of the mux
tree. The CLI checks the relation before publishing even a word design.

## 10. M8.1–2 · Library timing

The [timing model](../../synth-rs/crates/techlib/src/timing.rs) implements
the optional IR §7.1 cell field. One load axis makes fanout cost measurable
without introducing slew propagation. Retain separate transition tables
because their ordering can change between samples. Reject missing arcs at
validation and reject loads outside characterized ranges at evaluation.
Area-only libraries remain usable for M6 mapping. The [M8 notes](M8.md)
record the pre-layout assumptions, fixture and verification commands.

### M8.3–4 · Constraints and graph construction

[SDC binding](../../synth-rs/crates/techlib/src/sdc.rs) keeps one clock
and whole-port values outside the mapped design. This lets several
constraint sets reuse the same verified connectivity. Each
[graph](../../synth-rs/crates/techlib/src/graph.rs) is a fresh snapshot.
Count physical sink pins before looking up arc delays. A single pin can
affect multiple outputs or none. Reuse the validated combinational order
and keep setup checks separate from launch sources so feedback cannot
create an artificial combinational cycle.

### M8.5–7 · Static timing and path reporting

The [STA implementation](../../synth-rs/crates/techlib/src/sta.rs)
retains separate rising and falling launch records per net. This
prevents a full-period arrival from masking a worse half-cycle path.
Use the tightest required time at fanout while retaining each endpoint
deadline for reporting. Store the winning fanin index so path tracing
distinguishes two input pins attached to one net. Construct traces only
for requested paths. An omitted input delay follows its fanout even when
another predecessor has a known arrival.

### M8.8–10 · Remapping and CLI integration

The [CLI](../../synth-rs/crates/cli/src/timing.rs) reuses the M6 mapper
with cut bounds 2–4. Each cover sees the same retained AIG. Fresh timing
evaluates actual loads and pin bindings after both SAT checks. Selection
prioritizes worst setup slack and breaks ties by area, keeping the
incumbent on an exact tie. One failed trial cancels the update. Search
is limited to these area-based covers. The [harness](../../synth-rs/scripts/timing_test.sh)
checks one improvement and one unchanged result, including constraint
round-trip and RTL and mapped simulations.

## 11. M9 · Independent handoff review

The internal SAT chain ends at the mapped IR. The [M9 harness](../../synth-rs/scripts/m9_handoff.sh)
reads actual emitted bytes with Yosys and the functional cell models.
The combinational example also runs ABC on Yosys-generated BLIF. The
single-register example cuts the one matched Q and compares D, clock
and outputs over all binary inputs and shared states. No initialization
is assumed. This is a fixture-specific state correspondence.

The [evidence index](M9.md) preserves two frozen packages with inputs,
commands, raw logs, status codes and checksums. Fault injections run in
isolated copies so their failures are distinguishable from the accepted
results. ABC can exit zero for a mismatch, so check its verdict text.
[Production gaps](m9/production-gaps.md) remain open. M9 changes no
synthesis semantics, IR version or test requirements.

## 12. M10 · Phase 2 benchmarks and profiling

### M10.1–2 · Benchmark baseline

The [measurement contract](M10.md) fixes a release CLI flow and library.
The [runner](../../synth-rs/benchmarks/run.py) keeps the usual SAT limits
and checks the emitted designs against self-checking Icarus benches.
Record failures separately and preserve raw samples. CLI wall time
includes proof work. Compare within a workload family and use separate
pass measurements before attributing costs to any particular algorithm.
The suite adds no compiler dependency or serialized IR field.

### M10.3–4 · Opt-in profiling

Time command invocations and nested searches separately. Keep timing
out of proof reports and IR equality. A scoped collector on the calling
thread observes the common SAT entry point, including errors. It stores
statistics without keeping models or CNFs alive. Profile memory scales
with the number of searches in one command. If search moves to worker
threads, propagate the collection scope explicitly. Only the fixed
benchmark flow assigns roles to queries based on their order. Validate
these roles against the ordinary command reports and preserve raw logs.
See [measurements and trace format](M10.md#m103--command-timings).

### M10.5–6 · Sweep candidate cost and source selection

[Phase measurements](M10.md#m105--sweep-cost-breakdown) showed repeated
input processing across bit views, boundary matching, miters and CNF.
Use the ordered union of both roots' transitive input dependencies.
Retain arbitrary Qs on the same basis as primary inputs. A candidate
can only merge after UNSAT. Expand a local witness with false for
unobserved inputs and replay it on the entire original graph before
refinement. This choice can change subsequent candidates and local
search counters. Whole-graph proofs and budgets remain intact.

### M10.7–8 · SAT propagation

[Watch visit counts](M10.md#m107--sat-propagation-profile) showed
binary and ternary clauses dominate all nine cases. Keep both in the
existing watch lists to retain deterministic propagation and reason
order. Binary clauses can read the other literal directly. Ternary
clauses can inspect the unique third position. Retain the general
replacement scan for longer clauses. Compare ordered per-query work
and outcomes with profiling enabled, and measure wall time separately
with profiling disabled. No IR or search budget changes.

### M10.9–10 · Additional workloads and evidence review

Compare the original algorithms, reduced sweep inputs alone and both
optimizations under the same instrumentation. Balance run order and
require identical mapped bytes on completed cases. Preserve evidence
for the two tag comparisons blocked at bitblast. Both failed at
identical budgets before and after optimization. Record unknowns
separately and reject unexpected outcomes. The [handoff](M10.md#m1010--handoff)
retains both changes and identifies long-clause work as a follow-up.
The [offline audit](../../synth-rs/benchmarks/audit.py) checks archived
evidence separately from fresh release builds and simulations.

## 13. M11.1–10 · Tag comparison proof analysis

Replay the first SAT query against the archived M10 inputs and compare
all deterministic work counts. Retain both unknowns as regression
evidence. Keep the candidate builder private and inspect the exact
matched boundary in tests. Compare output-only checks, equivalent
equality representations and optional simulation probes independently.
The [M11 measurements](M11.md) show that the existing probes can
prove both blocked formulas with no change to the CNF. M11.7 evaluates a structural alternative.

The [branching study](M11.md#m114--which-hints-matter) instruments
the existing CDCL loop in unit tests only. Compare actual decisions,
conflict levels and learned-clause widths on the same formulas.
Complementary matches and apparent constants with nearby splits
were sufficient for these proofs. Keep full and one-split policies
as controls. Neither the cost of generating plans nor performance
on unrelated workloads follows from the measured search counts.

[M11.5–6](M11.md#m115--long-clause-propagation) cache the exact
partner of a long learned watch and store immutable learned clauses
as boxed slices. Preserve clause IDs, watch order, counters and proof
limits. Keep first-UIP minimization in tests. It shortened clauses
but left both wide structural proofs unresolved and increased watch
visits on the widest case.

[M11.7–8](M11.md#m117--complementary-matches-and-decomposition)
track the phase of local truth tables in the word proof when the
design contains Eq or Ne. The planner can follow XOR/XNOR pairs
through dual reductions. Both polarities remain ordinary SAT decisions.
Keep one query over all signals and sinks. Splitting by observable
repeated clause construction and lost shared learning on these cases.
All four tags passed the full flow with the original budgets.

[M11.9–10](M11.md#m119--full-regression) retain all 16 cases as the
extended suite. Compare prior successful mappings byte for byte and
keep M10 limit records separate from completed timings. The final
watch loop checks the partner table only for learned clauses. This
reduced measured overhead on the short-clause stream test. Archived
logs and the offline audit cover the ordinary and profiled flows.

## 14. M12 · External RTL compatibility

Freeze [17 upstream tops](M12.md#m122--frozen-corpus) before measuring
native support. Pin Git revisions and verify every RTL file and notice
against its SHA-256. Use the same file order, explicit top and default
parameters for each reference run. Track separately any later wrappers,
specializations, preprocessing or source edits. The two one-bit Gray
converters are smoke tests. Reference elaboration alone establishes
no native acceptance, functional correctness or mapping result.

[M12.3–4](M12.md#m123--native-compatibility-baseline) run all
17 tops through the unchanged release CLI. Keep the full first
diagnostic and last completed command. Three native designs pass
the required proofs and exhaustive two-state simulation, including
two smoke tests. Keep cumulative source edits confined to separate
word-level probes. Prioritize the observed directive forms, port
declarations and replication based on the measured blockers.

[M12.5–6](M12.md#m125--directives-and-multiple-files) combine parsed
file items into one ordered compilation unit. Preserve each declaration’s
own path and span. The supported directives do not introduce implicit
nets or timing behavior. Freeze inputs after synthesis to keep active
proofs tied to the loaded RTL. Treat `wire logic` as a net. Lower positive
constant replication through existing unsigned concatenation after a
checked width product. An unknown bitblast proof still blocks mapping.

[M12.7–8](M12.md#m127--clocked-processes-and-constant-expressions)
use the existing register checks for legacy clocked processes. Resolve
the reset by its guard and compare the clock and reset signal IDs
after hierarchy binding. Evaluate `$clog2` only on constant bit vectors.
For multipliers, follow structural SAT branching with the existing
simulation-guided decisions. The bitmap proof completes on the full
query with unchanged limits. Require all nine mappings in the runner
and keep independent simulation coverage separate.

[M12.9–10](M12.md#m129--independent-verification) require the
original RTL and emitted mapping to pass the same self-checking
bench. Keep Yosys checks independent of those vectors. Record reset,
startup and comparison windows, including the fixed width input in
the bounded bitmap query. Keep the 16-workload M11 suite separate
from corpus coverage and compare the archived mappings directly.

## 15. M13 · Generated hardware

[M13](M13.md) keeps the external corpus, educational cells, timeouts
and per-query proof limits fixed. Fold division and power before IR
construction. Lower static continuous drivers to individual signals so
that ordinary validation detects overlaps, missing inputs and cycles.
Separate unsigned wire arrays from clocked memory. Treat a wire
declaration assignment as a driver and reject variable initialization.

Preserve blocking order except where independent unsigned one-bit
addends can be reassociated modulo the accumulator width. Add extreme
input weights to the SAT decision heuristic. A full proof remains
mandatory. Check all three additional mappings against the original RTL
with separate simulation and unconstrained combinational miters.

## 16. M14 · Initialization and reset

[M14.1–2](M14.md) require explicit reset qualification and equality of
all observable outputs from the first reset edge onward. Preserve the
unspecified physical power-up policy in IR §2.4. Require an inductive
argument before eliminating an initializer. A one-step transformation
miter with shared state cannot establish power-up independence.
The paired RTL study supports arbiter and uart_tx. A post-reset data
mismatch excludes axis_register under this contract.

[M14.3–4](M14.md#m143--typed-variable-initializers) keep typed initial
values and target IDs outside the hardware IR. Validate the flat candidate
and block its release until reset qualification. Wildcard processes use
blocking combinational lowering with an additional check for a runtime
event source. No initializer becomes a driver or an inferred reset.

[M14.5–6](M14.md#m145--update-priority-and-reset-recognition) recognize
trailing synchronous overrides for the contracted reset. The checker
tries full state equality, then guarded equality, proving base, observation
and step. Qualified bit lowering expands synchronous controls into data
logic under a separate proof of every effective next bit. Existing
unqualified flows and the educational library stay unchanged.

[M14.7–10](M14.md#m147--arbiter) qualify arbiter and uart_tx. Keep the
independent bounded comparisons distinct from startup induction. The
unsafe axis_register result remains a negative test. All 12 previous
mappings and all 16 M11 regression mappings match.

## 17. Rules for extensions

Use the [IR contract](IR_SPEC.md) for invariants and versioning.
The document version is `0.2.0-draft` and the IR version is `0.2`.
New opcodes or required fields need a schema version change, tests and
an explicit spec update. Diagnostics carry a layer, stable code, message,
optional source location and notes. Use spans or origins when available.
Unsupported semantics fail explicitly. Never silently shorten a value,
tie an undriven signal, waive a failing test or claim unperformed checks.

Simulation and structural validation are the evidence available through
M3. M4 adds a relational oracle for matched observables and state boundaries.
From then on, a mismatch, unknown result, timeout or checker error must
block a functional transformation. Record exact scope, assumptions and
counterexamples. Later state recoding requires its own sequential argument.
See [the remaining plan](M3_REMAINING.md) before extending the CLI or
treating an earlier proposal as a settled interface.

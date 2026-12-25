# Design decisions through M3

[Resume guide](RESUME.md) · [M3 completion](M3_REMAINING.md) · [Curriculum](CURRICULUM.md) · [IR contract](IR_SPEC.md)

This record consolidates the project brief, milestone discussions, reviews
and the state of the code on 2026-12-25. It distinguishes user direction,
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
PDK, Liberty file, target frequency or area goal has been selected.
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
| AIG, planned M5 | How can Boolean structure be rewritten? | Two-input AND nodes and complemented edges. |
| Mapped netlist, planned M6 | Which library cells implement the function? | Named cell instances, pins and library models. |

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
| `ir` | `word.rs`, `builder.rs`, `validate.rs`, `bit.rs`, `bit_builder.rs`, `bit_validate.rs`, `diagnostic.rs`, `topology.rs` under `src/`. Shared types and validators independent of the parser. |
| `elaborate` | `src/{scope,constant,width,expr,lower,comb,sequential,hierarchy}.rs`. Connects AST to word IR. Uses `num-bigint` and `num-traits`. |
| `passes` | `src/bitblast/`, `const_prop.rs`, `dce.rs`, `hashing.rs`, `stats.rs` under `src/`. Production dependency is `ir`. Frontend and elaboration are test dependencies. |
| `emit` | `src/lib.rs` and `src/bit.rs` convert validated IR to deterministic text. Production dependency is `ir`. |
| `cli` | Cargo package `synth-rs-cli`, binary `synth-rs`, script and file orchestration in `src/main.rs`. |
| `techlib` | Placeholder for future Liberty and technology models. AIG and mapped types and several pass markers are also placeholders. |

The original brainstorming mentioned arena libraries, clap, serde, mutable
passes and external SAT engines. Those were options. Current code uses typed
numeric IDs, vectors and ordered maps/sets, a small handwritten CLI and pure
passes on borrowed input. No JSON/BLIF round trip is implemented. The
curriculum puts the future SAT engine in `passes`. Keep the seven-crate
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
`ProofStatus::NotProven` is intentional pending M4. See the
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

## 6. Rules for extensions

Use the [IR contract](IR_SPEC.md) for invariants and versioning.
The document version is `0.1.0-draft` and the IR version is `0.1`.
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

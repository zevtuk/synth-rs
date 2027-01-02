# Building an RTL Synthesis Tool in Rust: Curriculum and Field Guide

This curriculum is for a from-scratch, educational RTL-to-standard-cell synthesis
tool in Rust. Its target is **ASIC standard-cell netlists** produced from a
deliberately small, well-defined SystemVerilog subset. The emphasis is on
**mental models, invariants, correctness evidence, and the research landscape**,
not on collecting ad-hoc source-to-source rewrites.

The companion document [`IR_SPEC.md`](IR_SPEC.md) is the implementable contract
for every intermediate representation (IR) and lowering boundary. Read this
document for the map; read `IR_SPEC.md` before writing code for any milestone.

> Status of this curriculum: it describes target architecture and milestones,
> not implemented functionality. Only what is actually built and tested in the
> repository may be claimed as working.

---

## 1. How to use this curriculum

Each milestone has the same five fields:

| Field | Purpose |
| --- | --- |
| **Goal** | The single capability added at that milestone. |
| **What to build** | Concrete crates, data structures, passes, and diagnostics. |
| **Mental model** | The durable idea a learner should retain after the code is forgotten. |
| **Acceptance tests and evidence** | What must be run and observed, including the correctness oracle. |
| **AI brief** | A copy-pasteable prompt for briefing an implementation agent. Fill in repository-specific details before use. |

Work in order. Do not start a milestone by weakening the previous milestone's
tests. The milestone boundaries matter more than the amount of code: a solid
M2 with a shallow optimization pass is more useful than a broad optimization
pass built on an unchecked elaborator.

### 1.1 Canonical repository conventions

These names are fixed across this curriculum and `IR_SPEC.md`.

| Convention | Value |
| --- | --- |
| Rust workspace | `synth-rs/` with `synth-rs/Cargo.toml` |
| Crates | `sv-frontend`, `ir`, `elaborate`, `passes`, `techlib`, `emit`, `cli` |
| Binary | `synth-rs`, built from `cli` |
| CLI script mode | `synth-rs -p "<stmt>; <stmt>; ..."` |
| M0 script verbs | `read_verilog`, `synth`, `stat`, `write_verilog` |
| M0 example | `synth-rs -p "read_verilog a.sv; synth; write_verilog out.sv"` |
| Differential harness | `synth-rs/scripts/diff_test.sh` |
| Smoke example | `synth-rs/examples/and_gate.sv` plus a self-checking testbench |
| IR contract | `docs/synth-rs/IR_SPEC.md`, version `0.2.1-draft` (`ir_version: "0.2"`) |

At M0, `write_verilog` is deliberately an **identity passthrough of the source**
to prove the CLI, file plumbing, build, and differential harness end to end. It
is not synthesis. Later milestones replace that passthrough with real lowering
and emission, and the harness stops comparing bytes and starts comparing
behavior and equivalence.

### 1.2 The correctness stance

The project uses two complementary oracles, and never treats either as optional:

1. **Behavioral oracle (simulation).** Compile and simulate the original
   SystemVerilog and the synthesized netlist against independent self-checking
   testbenches with Icarus Verilog. Simulation finds concrete, time-dependent
   disagreements and exercises reset and boundary cases.
2. **Relational oracle (equivalence checking).** From M4 onward, build a miter
   of the reference and transformed combinational functions, encode it to CNF,
   and ask SAT whether any input makes outputs differ. UNSAT is evidence of
   equivalence for the stated boundary; SAT yields a counterexample that must
   be replayable or explainable.

Simulation alone can miss an input pattern, and equivalence checking alone can
use the wrong clock/reset or boundary assumptions. Passing tests does not prove
an implementation meets every requirement; it only provides the evidence that
was actually run. Never edit an expected value, delete a test, or suppress a
warning to make a tool look correct.

### 1.3 Research-first stance

For each milestone, ask three questions before coding:

- What mathematical object does this stage manipulate (AST, word DAG, bit DAG,
  AIG, mapped DAG, timing graph)?
- What invariant makes that object well formed, and what function or relation
  must survive the transformation?
- How do real tools (Yosys/ABC, OpenROAD, CIRCT, commercial synthesis) factor
  the same problem, and what do they intentionally leave to later stages?

The tool is a **teaching and research vehicle**. It is not a production
replacement for Design Compiler, Genus, or a Yosys/OpenROAD flow.

---

## 2. The big picture: synthesis is a compiler

Synthesis compiles a behavioral hardware description into a structural netlist
of library cells. Like a software compiler it has a front end, middle end, and
back end, but the semantics are different: hardware is concurrent, bit-accurate,
and stateful, and the object code must preserve behavior for every input and
every clock cycle.

| Stage | Input | Output | Core job |
| --- | --- | --- | --- |
| Front end | SystemVerilog text | AST with spans | Lex, parse, and reject anything outside the approved subset |
| Elaboration | AST + parameters | Word-level netlist | Evaluate constants, resolve widths/signedness, unroll generate, lower processes, flatten hierarchy |
| Middle end | Word-level or bit-level netlist | Optimized netlist / AIG | Constant propagation, dead-code elimination, structural hashing, AIG rewriting, balancing, SAT sweeping |
| Technology mapping | Bit-level logic + Liberty subset | Mapped netlist | Cover logic DAG with library cells; attach registers and pins |
| Timing/area | Mapped netlist + constraints | Reports and optionally constrained remapping | Delay calculation, static timing analysis, area accounting |
| Emission | Any IR or mapped netlist | Verilog / JSON / BLIF | Serialize for simulation, debug, or another tool without changing meaning |

### 2.1 Layered IR

The IRs are deliberately layered so each stage has a small job and a checkable
contract:

```text
SystemVerilog source
        |
        v
[AST]  syntax + spans; no hardware semantics yet
        |  elaborate: constants, types, processes, hierarchy
        v
[Word-level netlist]  multi-bit signals and word cells (add, mux, dff, ...)
        |  bit-blast: word operations become bit networks
        v
[Bit-level netlist]  1-bit wires + const/gate/mux/dff primitives
        |  lift combinational cones; cut at registers
        v
[AIG]  and-inverter graph with complemented edges; combinational
        |  rewrite, sweep, then cover with library cells
        v
[Mapped netlist]  library cell instances + explicit pin connections
        |  attach delays/constraints, emit
        v
Verilog netlist / reports / evidence
```

The [Typed RTL implementation track](#typed-rtl-implementation-track) splits
the AST-to-word step into frontend elaboration and shared hardware inference.
It preserves the word-level boundary for all later passes.

**Lowering** means a semantics-preserving transformation from a more abstract
layer to a more concrete layer. A lowering must state:

- which source constructs it accepts and which it rejects;
- what function or sequential relation it preserves;
- how state elements, clocks, resets, enables, widths, and signedness map;
- what invariants the output satisfies;
- what evidence (simulation, validation, equivalence proof) establishes the
  contract for the tested scope.

Lowering is not just "expanding syntax". Elaboration is where most of
SystemVerilog's semantic complexity is resolved; after elaboration, optimization
passes can reason about a small, explicit DAG.

### 2.2 The rule that keeps the layers honest

No layer may silently change width, signedness, reset behavior, or state count.
If a construct cannot be represented exactly in the target layer, the tool must
return a diagnostic with a source span, not approximate it. Examples: inferring
a latch for incomplete combinational assignment, tying an undriven net to zero,
treating `X` as `0`, dropping an unsupported `casex`, or mapping a flip-flop
with an unsupported reset into a different reset style.

---

## 3. Nine core mental models

These are the load-bearing ideas. If an implementation detail is forgotten,
these should remain.

| # | Mental model | What it means in practice | Common misconception |
| --- | --- | --- | --- |
| 1 | **Elaboration is constant folding + lowering + flattening** | SystemVerilog is resolved into one explicit word-level DAG per top module. Parameters and generate are compile-time; width/sign conversion becomes explicit cells; `if`/`case` in combinational code becomes muxes; `always_ff` becomes `dff` cells; hierarchy disappears. | "Parsing and elaboration are the same step." No: the parser preserves syntax; elaboration resolves semantics. |
| 2 | **Every register has an explicit clock/reset policy** | Each state bit names its clock, active edge, reset kind (none/sync/async), reset polarity, reset value, and optional enable. No inferred clocks, generated clocks, latches, or implicit power-up state. | "A `reg` is just a variable." In hardware it is state with clock and reset semantics. |
| 3 | **A netlist is a DAG; state cuts the cycles** | Combinational logic is a directed acyclic graph from drivers to loads. Registers connect the output of one combinational cone to the input of another, creating sequential feedback only across state elements. | "The whole netlist must be acyclic." Only the combinational graph is; Q-to-D paths through a flip-flop are legal feedback. |
| 4 | **Boolean optimization happens on AIGs and cut functions** | After bit-blasting, logic is an and-inverter graph. Structural hashing gives a canonical representation for a construction, rewriting and balancing reduce nodes/depth, and SAT sweeping proves internal equivalences before merging. | "Optimization is local peephole cleanup on words." The high-value wins happen on bit-level Boolean DAGs. |
| 5 | **Technology mapping is DAG covering over cuts** | Enumerate small-input cuts of the logic DAG, compute each cut's truth table/Boolean function, find library cells that implement it, then choose a cover minimizing area/delay while respecting fanout. | "Mapping is one-to-one replacement of gates with cells." A cell can cover several gates, and one gate can feed several cells. |
| 6 | **Correctness is a relation, proved by miter + SAT** | Two circuits are compared by driving both with the same inputs, XORing corresponding outputs (the miter), and asking SAT for a difference. UNSAT means no distinguishing input exists in the encoded model; SAT gives a witness. | "They simulate the same on my tests, so they are equivalent." Tests are samples; the miter quantifies over all inputs in the model. |
| 7 | **Timing is longest-path analysis on a timing graph** | With cell arcs and net loads, arrival times propagate forward, required times backward, and slack is the difference. Timing is a static graph computation, not a simulation measurement. | "A long simulation will show the critical path." Simulation only exercises the paths it sensitizes; STA covers structural paths. |
| 8 | **Area, timing, and power are coupled tradeoffs** | Faster cells and duplicated drivers cost area and power; upsizing helps delay but raises capacitance; restructuring changes depth and switching. Mapping needs an objective and constraints, not one universal optimum. | "Optimization just minimizes gate count." Minimum area may miss timing; minimum delay may explode area and power. |
| 9 | **Synthesis is not signoff** | Synthesis produces a logically equivalent gate-level netlist and estimates. Physical design, STA with extracted parasitics, IR drop, EM, DFT/scan, low-power intent, and foundry signoff are separate steps with separate evidence. | "It passes synthesis and simulation, so it is tape-out ready." No. Synthesis is one bounded transformation in a much larger flow. |

### 3.1 Elaboration: the hardest "front-end" work

Elaboration resembles a partial evaluator for a hardware language. Parameters
and `generate` conditions must be evaluated before hierarchy can be flattened.
Expression widths and signedness must be resolved according to the language
rules, and the result must be made explicit because the word-level IR has no
implicit coercion. Procedural blocks must be converted to dataflow: a complete
combinational process becomes mux/logic networks; an incomplete one is a latch
and must be rejected; a clocked process becomes `dff` cells plus next-state
logic. Hierarchy flattening must preserve port connections and produce stable,
non-colliding names.

### 3.2 Sequential semantics are a boundary, not an afterthought

Combinational equivalence is a function from inputs to outputs. Sequential
equivalence is a relation over traces, initialized by reset and clocked by
edges. Keep these separate in your mind and in the IR: registers are cut
points for combinational AIG work, and sequential proof obligations (bounded
depth, reset assumptions, state correspondence) must be stated explicitly when
registers are transformed.

---

## 4. Research and industry landscape

The point of this section is orientation: know which ideas are mature, where
they live in real tools, and what is research rather than a solved default.

### 4.1 Open-source synthesis stacks

| Project | Role | What to learn from it |
| --- | --- | --- |
| **Yosys** | Open synthesis framework with RTLIL, front ends, pass manager, and many optimization/techmap passes. | Clean separation of front end, coarse/fine IR, pass scripting, `stat`, `equiv_*`, `miter`, `techmap`, and `abc` integration. The `synth-rs` pass pipeline is intentionally a small echo of this architecture. |
| **ABC** | Berkeley logic synthesis and verification system. | AIG as a compact Boolean DAG, structural hashing, rewriting, balancing, SAT sweeping, cut-based technology mapping, and `cec`/equivalence commands. Most advanced open combinational optimization ideas land here first. |
| **OpenROAD / OpenROAD-flow-scripts (ORFS)** | Open physical implementation flow around synthesis, floorplanning, placement, CTS, routing, and STA. | How logical synthesis hands off a netlist, SDC, and libraries to physical design; why synthesis estimates are not final timing. RTL-to-GDS flows orchestrate multiple tools rather than one monolithic binary. |
| **OpenLane** | Open-source RTL-to-GDS flow (with variants using Yosys and other tools). | Flow reproducibility, design configuration, and the many artifacts beyond a netlist (reports, logs, metrics). Useful as a model for evidence packaging, not as a synthesis algorithm source. |
| **SymbiYosys / SBY** | Formal verification front end using Yosys and solvers. | How formal properties, bounded/unbounded proofs, and counterexample traces are packaged. Relevant to sequential equivalence and verification harness design. |

### 4.2 Open PDKs and standard-cell libraries

- **SkyWater SKY130**: widely used open 130 nm process PDK with open standard
  cells and Liberty timing views; the default teaching example for an open
  RTL-to-GDS flow.
- **GF180MCU**: GlobalFoundries 180 nm open PDK family, with digital standard
  cells and I/O/analog offerings.
- **IHP SG13G2**: open 130 nm BiCMOS PDK with an open digital cell library.
- **ASAP7**: predictive 7 nm standard-cell/PDK research kit, not a foundry
  tape-out process, but useful for studying advanced-node cell libraries and
  design-space exploration.

For this project the PDK matters only through its **Liberty subset**: cell
names, pins, Boolean functions, area, flip-flop/reset attributes, and timing
arcs. A Liberty parser is a contract problem first and a performance problem
later. Never assume a Liberty file is complete or consistent; validate what
the mapper uses.

### 4.3 Modern SystemVerilog and compiler infrastructure

- **slang**: a modern, high-quality SystemVerilog compiler front end (parsing,
  elaboration, diagnostics). Study its diagnostics, preprocessing, and type
  system; do not attempt to match all of IEEE 1800 in this project.
- **Surelog / UHDM**: a SystemVerilog front end and its unified hardware data
  model, used in several open flows. UHDM illustrates the value of a stable
  serialized elaborated model between tools.
- **CIRCT / MLIR**: compiler infrastructure for hardware with dialects for
  combinational logic, state, FSMs, and SystemVerilog lowering. Its dialect
  layering and progressive lowering are a strong conceptual match for this
  curriculum, even though `synth-rs` uses hand-written Rust IRs rather than
  MLIR.
- **RTLIL (Yosys)**: a pragmatic textual/binary IR with cells, wires, and
  processes. Reading RTLIL dumps is an excellent way to see elaboration and
  pass effects concretely.

### 4.4 Logic synthesis research threads

- **AIG rewriting and structural hashing** (Brayton, Mishchenko, and the ABC
  line of work): canonical DAG construction, cut-based local rewriting,
  balancing for depth, and redundancy removal.
- **SAT sweeping**: use simulation to find candidate equivalent internal nodes,
  then prove each candidate with SAT and merge the proven ones. A key bridge
  between simulation and formal reasoning.
- **Cut-based technology mapping**: enumerate k-feasible cuts, compute Boolean
  functions, match against library cells (possibly with pin permutation and
  inversion), and solve a covering problem on the DAG.
- **Mockturtle and EPFL benchmarks**: a lightweight C++ logic synthesis library
  and standard benchmark suites (including AIG/mapped and arithmetic circuits)
  used to compare optimization and mapping algorithms. Good source of
  reproducible experiments.
- **E-graph synthesis (egg, egglog)**: represent many equivalent circuits in an
  e-graph with rewrite rules and extract a cheapest circuit under a cost model.
  Promising for exploring rewrite spaces; extraction cost models and rule
  soundness are the hard parts. Treat as a research extension, not the M5
  baseline.
- **ML/RL-guided optimization**: learn pass ordering, rewriting choices, cell
  selection, or design-space exploration. Results are often benchmark- and
  library-sensitive. Any learned choice must still be validated by the same
  equivalence and timing checks; never let a model bypass correctness.

### 4.5 Formal equivalence and verification

Combinational equivalence is mature: miter + SAT, or structural/functional
matching with SAT for hard points. Tools include ABC's `cec`, Yosys's
`equiv_*`/`miter` flows with external solvers, and commercial LEC tools
(Formality, Conformal). Sequential equivalence is harder: state correspondence
may be unknown, reset assumptions matter, and bounded checks only cover a
finite depth. For this project, always state the exact equivalence relation,
reset initialization, and bound; a bounded pass is not a full proof.

### 4.6 Tape-out reality

Production tape-out flows use commercial synthesis (Design Compiler, Genus) or
mature open flows (for example Yosys/ABC plus OpenROAD/OpenSTA with a qualified
PDK), followed by physical design, extraction, signoff STA, DRC/LVS, DFT, and
power/IR/EM checks. This curriculum builds a small synthesizer to learn the
core transformations and their correctness obligations. Its output must be
treated as educational or research RTL, and any serious use must include an
independent equivalence check against the source and a real implementation and
signoff flow.

---

## 5. Milestones

### M0 - Skeleton, IR contract, and test oracle

**Goal.** Establish a buildable workspace, the IR contract, and a trustworthy
end-to-end harness before any synthesis algorithm exists.

**What to build.**
- The `synth-rs/` workspace with all seven crates and the `synth-rs` binary.
- A minimal script-mode CLI supporting `-p`, `-h`, `--version`, and the M0 verbs
  `read_verilog`, `synth`, `stat`, `write_verilog`.
- IR type/serialization skeletons and validators matching `IR_SPEC.md` section 9
  (only the M0 session path must work).
- `scripts/diff_test.sh`, `examples/and_gate.sv`, and a self-checking
  testbench for `and_gate`.
- M0 `read_verilog` loads source bytes; `synth` is a no-op that requires a
  loaded source; `stat` prints a minimal summary; `write_verilog` requires one
  loaded, synthesized source and writes the exact bytes read. This identity
  passthrough is a harness proof, not a lowering.

**Mental model.** Build the measuring instrument before the experiment. A
synthesis result is trustworthy only relative to a reference and a repeatable
comparison; at M0 the reference and result are byte-identical by construction,
which isolates plumbing bugs from semantic bugs.

**Acceptance tests and evidence.**
```sh
cd synth-rs
cargo build --workspace
cargo test --workspace
./target/debug/synth-rs --version
./target/debug/synth-rs -h
mkdir -p build/m0
./target/debug/synth-rs -p "read_verilog examples/and_gate.sv; synth; write_verilog build/m0/out.sv"
diff -u examples/and_gate.sv build/m0/out.sv
./scripts/diff_test.sh
```
`--version` and `-h` exit 0. The script exits 0, the byte diff is empty, and the
testbench prints a PASS line with Icarus. A missing input file, unknown verb, or
malformed script exits nonzero with a diagnostic on stderr and does not write
the output. Record explicitly that M0 has no equivalence engine and that byte
identity is the only M0 oracle.

**AI brief.**
```text
Implement milestone M0 of synth-rs in this repository, following docs/synth-rs/CURRICULUM.md and docs/synth-rs/IR_SPEC.md exactly. Create the synth-rs/ Cargo workspace with crates sv-frontend, ir, elaborate, passes, techlib, emit, and cli; the binary is synth-rs. Implement the M0 script CLI: -h, --version, and -p with verbs read_verilog, synth, stat, write_verilog. M0 write_verilog MUST be a byte-exact identity passthrough of the single source read by read_verilog; synth is a no-op that requires a loaded source; stat exits 0 with a minimal summary; write_verilog requires a loaded, synthesized source. Unsupported verbs/arity/options must exit nonzero with stderr diagnostics and no output file. Add synth-rs/scripts/diff_test.sh, synth-rs/examples/and_gate.sv, and a self-checking Icarus testbench. Script parsing: statements separated by ';', whitespace-separated tokens, no quoting required at M0. Do not implement a parser or any synthesis pass. Do not edit files outside synth-rs/. Report changed files, commands run, and exact results. Stop and ask if a requirement conflicts.
```

### M1 - Parser for the approved SystemVerilog subset

**Goal.** Turn source text into a span-preserving AST for a documented,
synthesis-oriented subset, and reject everything else with precise diagnostics.

**What to build.**
- Lexer and recursive-descent/precedence parser in `sv-frontend`.
- AST types for the constructs listed in `IR_SPEC.md` section 3: modules and
  ports, nets/reg/logic declarations, parameters/localparams, generate
  regions, continuous assignments, `always_ff`, `always_comb`, statements
  (blocking/nonblocking assignment, `if`/`else`, `case`, begin/end), expressions
  (literals, identifiers, unary/binary/ternary, concatenation, bit/part select),
  and module instantiations.
- Required spans on every AST node and structured diagnostics. The exact
  grammar and operator precedence table belong in the milestone's subset
  document; unsupported syntax is a hard error, never a skipped token.

**Mental model.** The parser is a gatekeeper, not a semantic resolver. It
records what the designer wrote, including exact locations, and refuses
anything it cannot represent unambiguously. Ambiguity deferred to later stages
becomes silent mis-synthesis.

**Acceptance tests and evidence.**
- A valid corpus covering each supported construct parses and matches Icarus
  syntax acceptance; snapshots or structural assertions verify AST shape and
  spans.
- Invalid and unsupported corpus entries (for example classes, interfaces,
  `casex`, delays, real types, testbench constructs, unknown attributes) fail
  with a nonzero exit and file/line/column diagnostic; no panic or silent drop.
- Precedence, literal sizing/signedness token retention, nested generates, and
  malformed input have focused unit tests.
- Parse-only milestone: no equivalence claim; existing M0 harness still passes.

**AI brief.**
```text
Implement milestone M1 (SystemVerilog parser) in the sv-frontend crate of synth-rs, following docs/synth-rs/IR_SPEC.md sections 2-3 and the subset list in this brief. Build lexer + parser producing span-carrying AST for: modules/ports, wire/reg/logic declarations, parameter/localparam, generate for/if, continuous assign, always_ff with posedge/negedge clock, always_comb, blocking/nonblocking assignments, if/else, case with default, begin/end, literals, unary/binary/ternary operators, concat, bit/part selects, and module instances. Every AST node must carry a SourceSpan (file, byte offsets, line/column). Unsupported constructs MUST be hard parse errors with a span, never ignored or recovered silently. Add positive and negative tests; compare valid subset acceptance with Icarus where practical. Do not elaborate widths, lower processes, or change other crates. Keep the M0 CLI and diff_test.sh green. Report the exact grammar covered, commands run, and results; ask if the subset is ambiguous.
```

### M2 - Elaboration to a word-level netlist

**Goal.** Resolve a top module and all hierarchy into one flat word-level
netlist with explicit widths, signedness, combinational cells, and `dff` cells,
or reject the design with a precise reason.

**What to build.**
- `elaborate` producing `ir` word-level IR (`IR_SPEC.md` section 4): constant
  parameter evaluation, generate unrolling, width/signedness resolution with
  explicit extend/slice/concat cells, signed/unsigned comparisons, and
  deterministic name flattening.
- Lowering of continuous assigns and complete `always_comb` processes to
  combinational cells/muxes; lower `always_ff` to `dff` cells with explicit
  clock edge, reset kind/polarity/value, and enable.
- Detection and hard errors for latches, combinational loops, multiple
  drivers, undriven signals, unsupported clocks/resets, unresolved instances,
  and unsupported constructs.
- A word-level validator and a word-level Verilog emission path sufficient to
  simulate the netlist with Icarus.

**Mental model.** Elaboration is a partial evaluator followed by lowering and
flattening. Hardware has no implicit casts: every width change, sign extension,
mux, and register control must become an explicit IR object whose behavior can
be simulated and later proved.

**Acceptance tests and evidence.**
- Word-level invariant validator passes on all accepted outputs.
- Differential simulation with Icarus: original behavioral source and emitted
  word-level netlist both pass the same self-checking testbench. Cover reset
  (sync/async, polarity), enable, wraps at width boundaries, signed and unsigned
  arithmetic/comparison, nested if/case, parameters/generate, and hierarchy.
- Negative tests require errors for inferred latch, multi-driver, undriven net,
  generated/gated clock, unsupported reset value, `X`/`Z`, unresolved module,
  and unsupported operators; no output is emitted on failure.
- Formal equivalence is not available until M4; state that limitation in the
  evidence.

**AI brief.**
```text
Implement milestone M2 (elaboration) in the elaborate crate of synth-rs, targeting the word-level IR in docs/synth-rs/IR_SPEC.md section 4. Input: sv-frontend AST for the approved subset. Output: one flat top-level word netlist. Resolve parameters and generate at compile time; resolve all expression widths and signedness and insert explicit copy/extend/slice/concat cells; lower continuous assigns and complete always_comb to combinational cells and muxes; lower always_ff to dff cells with explicit clk edge, reset kind/polarity/value, and enable. Flatten all hierarchy with deterministic collision-free names. Reject latches, incomplete combinational assignments, multiple drivers, undriven signals, combinational loops, derived/gated clocks, illegal resets, X/Z, and unsupported constructs with spans and error codes from IR_SPEC. Add a validator for all word-level invariants, word-level Verilog emission for simulation, and positive/negative tests compared against Icarus behavioral simulation. Do not implement Boolean optimization or technology mapping. Keep M0 and M1 tests passing. Report changed files, assumptions, and exact command output.
```

### M3 - Bit-blasting, constant propagation, DCE, and structural hashing

**Goal.** Lower the word-level netlist to 1-bit primitives and run the first
correct, observable-preserving optimization passes.

**What to build.**
- Bit-level IR (`IR_SPEC.md` section 5) and a bit-blaster for every word cell:
  constants, bitwise logic, mux, slice/concat/extend, reductions, arithmetic,
  comparisons, shifts, and per-bit `dff` lowering with shared controls.
- Bit-level validator: single driver per bit, all loads driven, combinational
  acyclicity, topological order, legal registers/clocks/resets.
- Passes in `passes`: constant propagation, dead-code elimination (preserve all
  state and all logic feeding outputs or state inputs), and structural hashing
  (deduplicate identical cells/primitive networks deterministically).
- Statistics (`stat`) for cell/bit counts before and after each pass.

**Mental model.** Bit-blasting removes word-level arithmetic from the
optimizer's vocabulary. Each bit is a Boolean signal and every word operation
is a small Boolean network; a netlist is a DAG whose nodes are bit-level
drivers. Optimization is safe only when it preserves the Boolean function at
every observable boundary, including next-state and control pins.

**Acceptance tests and evidence.**
- Bit-level validator passes after bit-blast and after each pass.
- Exhaustive simulation for all small-width cells and randomized differential
  simulation against Icarus on the word-level corpus (including arithmetic
  overflow and signed comparisons).
- Targeted tests that constant propagation folds a known cone, DCE removes
  logic that reaches no output or state input while preserving state, and
  structural hashing merges identical primitives without changing outputs.
- Negative tests retain all M2 failures. M4 will add SAT equivalence; at M3 the
  evidence is simulation plus structural invariants, not proof.

**AI brief.**
```text
Implement milestone M3 in synth-rs: bit-level IR, bit-blasting, constant propagation, DCE, and structural hashing. Follow docs/synth-rs/IR_SPEC.md section 5 and the pass contract in section 8. Add bit-primitive types (const0/1, buf, not, and2, or2, xor2, nand2, nor2, xnor2, mux2, dff with explicit control) and lower every word-level cell exactly, LSB=0, per-bit dffs sharing clock/reset/enable. Implement a validator for single driver, no undriven loads, combinational DAG acyclicity, and topo order. Implement const_prop, dce (never remove state or logic feeding state inputs/outputs), and bit-level structural hashing as pure passes with stats. Test exhaustively on small widths and differentially against Icarus with self-checking testbenches. No AIG, technology mapping, or SAT yet. Do not weaken M2 negative tests. Report exact stats, commands, and results.
```

### M4 - Miter, CNF, and SAT equivalence checking

**Goal.** Add the relational correctness oracle: prove combinational equivalence
of two bit-level netlists or produce a counterexample, and gate all later
functional passes on it.

**What to build.**
- An equivalence module in `passes` (no new workspace crate unless explicitly
  approved): map corresponding primary inputs and outputs, build a miter by
  XORing each output pair and ORing the differences, encode to CNF with
  Tseitin variables, and solve with an in-repo SAT solver (CDCL with
  deterministic decisions and conflict analysis).
- Result type: `Equivalent` only on UNSAT; `Different` with an input assignment
  witness on SAT; explicit `Unknown`/timeout is an error, never "equivalent".
- Counterexample replay: evaluate both circuits on the witness under
  simulation-compatible semantics; optionally compare with Icarus trace.
- A reusable script/API for the differential harness to call equivalence on
  supported cones. Sequential boundaries are cut points with explicit
  correspondence; sequential equivalence is not claimed at M4.

**Mental model.** Equivalence is a quantified question: does there exist an
input assignment that separates the outputs? The miter turns that into one
Boolean formula; CNF encodes it; SAT either proves no assignment exists
(UNSAT) or exhibits one (SAT). Simulation only suggests candidates and replays
witnesses.

**Acceptance tests and evidence.**
- Known equivalent pairs (commutativity, De Morgan, constant folding, mux
  rewrites) return `Equivalent`; known inequivalent pairs return `Different`
  with a witness that actually toggles an output.
- Exhaustive cross-check on small circuits against truth tables; randomized
  circuit pairs; SAT solver unit tests on small formulas including UNSAT and
  satisfiable cases.
- Wire the M3 passes through the checker: each pass output must be equivalent
  to its input. If the checker returns `Unknown` or errors, the pipeline fails
  rather than emitting a netlist.
- Icarus differential tests remain part of acceptance; neither oracle replaces
  the other.

**AI brief.**
```text
Implement milestone M4 (combinational equivalence checking) in synth-rs under the passes crate (or an explicitly approved internal module): miter construction, Tseitin CNF encoding, and an in-repo CDCL SAT solver. Inputs are two bit-level netlists with mapped primary inputs and outputs, with DFF boundaries treated as cut points. Return Equivalent only for UNSAT, Different with a replayable counterexample witness for SAT, and an explicit error for timeout/unknown. Add witness evaluation and tests: known equivalent/inequivalent pairs, small exhaustive cross-checks, and solver unit tests. Integrate a gate so every functional pass from now on checks output equivalence against its input and refuses to emit on failure/unknown. Do not claim sequential equivalence. Preserve M0-M3 tests and report commands/results plus any solver limits.
```

### M5 - AIG and Boolean optimization

**Goal.** Represent combinational logic as a hash-consed and-inverter graph
(AIG) and optimize it while preserving function, with SAT equivalence gating
every pass.

**What to build.**
- AIG IR (`IR_SPEC.md` section 6): node 0 is constant 0, primary inputs, and
  2-input AND nodes with complemented edges. Canonical structural hashing:
  simplify constants/duplicates/complements, sort the two fanins into a
  canonical order, and hash-cons each AND node.
- Lifting from the bit-level netlist into AIG cones, with DFF Q/D boundaries
  and control pins recorded in an explicit boundary map; AIG itself is
  combinational.
- Optimization passes in `passes`: AIG balancing for depth, cut-local rewriting
  (subject graph/dictionary replacements), and SAT sweeping (simulation to find
  candidate equivalent nodes, SAT to prove them, merge only proven pairs).
- Node/literal/level statistics and per-pass evidence that output AIG is
  functionally equivalent to input AIG.

**Mental model.** An AIG is a compact Boolean DAG where every node is an AND
and inversion sits on edges. Structural hashing makes construction canonical;
rewriting and balancing change structure without changing the function of the
cones; SAT sweeping discovers and proves redundancies that local rewriting
cannot see. Canonical form does not imply two AIGs are functionally equal: only
an equivalence check establishes that.

**Acceptance tests and evidence.**
- Structural canonicalization tests: repeated construction yields the same
  node table; constant/complement rules; fanin order independence.
- Every rewrite and sweep is followed by miter+SAT equivalence against the
  input cone; SAT sweeping must retain the SAT proof obligation, not trust
  simulation candidates. Sweep witnesses must show the candidate equivalence or
  reject it.
- Benchmark-style tests (small adders, comparators, mux trees, redundant logic)
  report node/depth reductions and confirm function with SAT; differential
  Icarus simulation remains green for full designs.
- Boundary map preserves every DFF and I/O; no state merging or sequential
  optimization occurs in M5.

**AI brief.**
```text
Implement milestone M5 (AIG and Boolean optimization) in synth-rs. Follow docs/synth-rs/IR_SPEC.md section 6. Add AIG types (const0 node, primary inputs, 2-input AND nodes, complemented edges), canonical structural hashing, and a bit-netlist-to-AIG lift that cuts at DFFs and records an explicit sequential boundary/control map. Implement balancing, local cut-based rewriting, and SAT sweeping (simulation candidates + SAT proof before merging) as pure passes with node/depth stats. Every pass MUST prove its output equivalent to its input with the M4 miter+SAT engine and fail on SAT/unknown. Add canonicalization, equivalence, and benchmark tests plus Icarus differential regression. Do not do technology mapping or sequential optimization. Report node/depth statistics, proof results, and exact commands.
```

### M6 - ASIC technology mapping

**Goal.** Turn optimized bit-level logic into a netlist of real standard cells
from a Liberty subset, using cut enumeration and DAG covering, with a proof
that the mapped netlist implements the input logic.

**What to build.**
- `techlib`: a Liberty subset parser and validated cell models: cell name,
  area, input/output pins, Boolean function for each output (as a truth table
  or parseable expression with pin permutation/inversion support), sequential
  cell metadata (clock edge, reset/preset, enable), and optional scalar delay
  for initial mapping cost. Unsupported Liberty constructs must error, not be
  guessed.
- `passes`: k-feasible cut enumeration on the bit-level DAG (or AIG), truth
  table computation per cut, library-cell matching with pin binding, and a
  DAG-covering dynamic program minimizing area and/or delay. Include tie-cell
  handling for constants.
- Sequential mapping: map each register to a compatible library flip-flop
  (matching edge/reset/enable semantics) and combinational D inputs to covers.
  If no exact cell exists, return an explicit error; do not change reset
  semantics.
- `emit`: mapped standard-cell Verilog with instances, named pin connections,
  and explicit clock/reset pins.

**Mental model.** Technology mapping is DAG covering over cuts. Logic nodes
are not replaced one-for-one: a cut with k inputs has a Boolean function, and
any library cell implementing that function can cover the whole cut. Choosing
the best set of overlapping cuts is a covering optimization; matching must
prove exact truth-table equivalence including inversion and pin permutation.

**Acceptance tests and evidence.**
- Techlib parser tests cover supported Liberty cells and reject malformed or
  unsupported constructs; each cell's truth table is cross-checked.
- Cut enumeration finds the expected cuts on small DAGs; covering matches an
  exhaustive optimum on tiny examples.
- Mapped netlist validation: every instance resolves to a library cell, all
  required pins are connected, output pins have single drivers, all loads are
  driven, tie cells drive constants, and every DFF retains its clock/reset.
- SAT LEC compares the mapped combinational netlist (using library cell Boolean
  models) against the pre-map bit-level netlist; Icarus simulation uses
  behavioral library models and the standard testbench. Negative tests reject
  cells with unsupported functions or unmatched reset/edge requirements.

**AI brief.**
```text
Implement milestone M6 (ASIC technology mapping) in synth-rs. Build techlib (Liberty subset parser + cell Boolean/sequential models + area and optional delay) and passes for k-feasible cut enumeration, truth-table computation, cell matching with pin binding, and area/delay DAG covering. Map sequential cells only to library flip-flops with exactly matching edge/reset/enable semantics, else hard-error. Emit mapped standard-cell Verilog with explicit pin connections and clock/reset pins; handle constants with library tie cells. Validate every mapped netlist invariant in docs/synth-rs/IR_SPEC.md section 7. Prove each mapped result combinationally equivalent to its input using library cell Boolean models and the SAT checker; run Icarus differential simulation with behavioral cell models. Add parser, cut/cover, mapping, and negative tests. No timing optimization beyond a simple mapping cost and no physical design. Report area/cell stats, proof results, and commands.
```

### M7 - Sequential logic and memories

**Goal.** Handle stateful constructs systematically: normalize flip-flops,
extract and re-encode finite-state machines, and lower small memories to
standard-cell logic with explicit semantics and bounded sequential evidence.

**What to build.**
- Flip-flop normalization: lower supported reset/enable/clock-edge patterns to
  a canonical `dff` form and, when mapping, to exact available library cells.
  Record any transformation as a sequential relation with reset assumptions and
  state correspondence; reject patterns whose reset/edge semantics cannot be
  preserved.
- FSM extraction: identify state registers and next-state/output cones for a
  documented subset; optionally re-encode state bits (for example one-hot from
  binary) only when reset encoding, unreachable states, and output behavior are
  defined. Unreachable/illegal states must be handled by the spec, not by
  assumption.
- Memory lowering: for a small synchronous memory subset with fixed port
  timing, lower reads to mux trees and writes to register enables or per-entry
  state, preserving read-during-write and collision behavior. The concrete
  memory semantics and size limits must be fixed in the milestone brief before
  coding; inference of vendor RAM macros is out of scope.

**Mental model.** Registers break combinational cycles, but an optimization
across registers changes the state relation. Sequential equivalence must be
stated over traces from reset (or over all states if proven), and bounded
checks are evidence only up to their depth. Memories are state arrays with
port semantics; lowering is only correct when read/write ordering and
collisions are explicit.

**Acceptance tests and evidence.**
- Reset/clock/enable truth-table and trace tests for every normalized DFF form;
  Icarus simulation covers async assertion between edges and sync behavior.
- FSM tests compare original and re-encoded machines from reset over bounded
  traces and, where the subset permits, with SAT-based sequential equivalence
  or induction; report depth, reset assumption, and any unreachable-state
  assumption. Counterexamples are replayed in Icarus.
- Memory tests cover writes, reads, read-during-write policies, address bounds,
  and reset behavior; invalid/unsupported memory constructs error explicitly.
- All earlier combinational LEC checks remain; no sequential optimization is
  accepted on simulation alone.

**AI brief.**
```text
Implement milestone M7 (sequential logic and memory lowering) in synth-rs. First write a short scoped proposal in the milestone notes fixing the supported FF normalization forms, FSM subset and encoding, memory port/read-during-write/collision semantics, and size limits; stop and ask if docs/synth-rs/IR_SPEC.md is silent. Then implement: canonical FF normalization with exact clock/reset/enable preservation; FSM extraction and optional re-encoding with explicit reset and unreachable-state semantics; lowering of the approved synchronous memory subset to DFF/mux logic. Preserve or explicitly map library FF reset/edge variants and hard-error on unsupported cells. Add sequential equivalence evidence (bounded SAT/induction where applicable with stated depth and reset assumptions) plus Icarus trace tests for reset release, enables, FSM transitions, and memory collisions. Do not infer RAM macros, alter unapproved behavior, or claim unbounded sequential equivalence without a proof. Report scope, assumptions, depths, and exact results.
```

### M8 - Timing, area, and minimal constraints

**Goal.** Estimate cell and net timing from the library, compute static timing
on the mapped netlist under a minimal SDC subset, account for area, and produce
actionable reports without claiming physical signoff.

**What to build.**
- A documented library timing model (pin capacitance, cell arc delays as a
  function of input slew/load or a declared simpler model, and sequential
  setup/clock-to-Q constraints as supported). Unsupported Liberty timing
  constructs must be rejected or explicitly marked absent, never zero-filled
  silently.
- A timing graph over mapped instances: forward arrival times, backward
  required times, setup slack along launch/capture paths, and reporting of the
  worst paths. State whether hold/min-delay is supported; if not, say so.
- Minimal SDC parser for the approved subset (clock period on a port, input and
  output delays, output load; any additional command must be explicitly
  scoped). Validate references and reject unsupported constraints.
- Area reporting (sum of instance areas) and optional timing/area-driven
  remapping or area recovery using the M6 covering machinery. Any netlist
  change is followed by LEC and fresh timing analysis.
- Net delay assumptions must be explicit (for example zero wire delay or a
  documented external wire-load/load assumption); there is no placement or
  extraction here.

**Mental model.** Timing is longest-path analysis on a graph of delays, not a
simulation measurement. Required time at a capture register minus arrival time
gives slack; a negative slack means the constraint fails in that model. Timing
and area are coupled objectives: upsizing or duplicating logic can fix delay
while increasing area and load. Constraint sanity is part of correctness: an
unconstrained path proves nothing about timing closure.

**Acceptance tests and evidence.**
- Hand-computed small combinational and register-to-register examples match
  the arrival/required/slack calculations; critical path labels are checked.
- SDC parser accepts the approved subset and rejects malformed or unsupported
  constraints with diagnostics; missing clocks/ports error clearly.
- Area sums match the library values. Any remapped netlist passes SAT LEC and
  reports before/after area and slack under the same constraints.
- Icarus simulation remains the behavioral oracle. The report states clearly
  that delays are pre-layout estimates and that holding/setup signoff requires
  extracted parasitics and a signoff STA tool.

**AI brief.**
```text
Implement milestone M8 (timing, area, and minimal constraints) in synth-rs. Define and document a Liberty timing subset (pin caps, cell arcs with a clear delay model, setup/clock-to-Q where supported) and a small SDC subset (create_clock on a port, set_input_delay, set_output_delay, set_load) with explicit units. Build a timing graph over the mapped netlist, compute arrival/required/setup slack and worst paths, report area, and reject unsupported/malformed library or constraint data. Optional timing/area remapping must be followed by SAT LEC and fresh STA. Do not model placement or extracted parasitics; label all results pre-layout. Add hand-verified unit tests, parser negative tests, remap LEC tests, and preserve prior harnesses. Report exact commands, reports, assumptions, and limitations.
```

### M9 - Tape-out boundary and handoff documentation

**Goal.** Define honestly what the synthesizer does and does not produce, and
what must happen before any real tape-out or production use. This milestone
produces documentation, capability matrices, and auditable handoff checks, not
new synthesis magic.

**What to build.**
- A capability and limitation matrix by subset: supported SystemVerilog,
  sequential/memory forms, Liberty/SDC subset, timing model, and known proof
  bounds.
- A handoff checklist: exported mapped Verilog, reference source, equivalence
  obligation and evidence, constraints, library/PDK versions, and known gaps.
- A gap analysis for signoff-adjacent topics the tool does not implement:
  scan/DFT insertion, low-power intent (UPF/CPF), multi-voltage/power domains,
  clock-domain crossing verification, physical synthesis/placement/routing,
  extraction, signoff STA, IR/EM, and foundry DRC/LVS.
- Guidance for independent LEC: how to run an external checker such as ABC
  `cec`, a Yosys equivalence flow, or commercial LEC on the emitted netlist
  against the reference, and how to record its evidence without claiming it was
  run when it was not.

**Mental model.** Synthesis is one link in a chain of custody. Correctness of
a transformation is bounded by its input subset, assumptions, and proof
method. Tape-out is a physical and signoff process, not a property that a
synthesized Verilog file can carry by itself.

**Acceptance tests and evidence.**
- Documentation review confirms every capability claim links to an executable
  check or is labeled unverified/unsupported; no example claims signoff.
- Handoff checklist run on the `and_gate` example and at least one sequential
  example, producing references, constraints, logs, and a clear evidence index.
- If an external LEC tool is available, its exact command and output are
  recorded; if unavailable, the gap is stated explicitly. Do not install tools
  or fabricate results.
- All prior checks still pass; no test or proof obligation is weakened by the
  documentation pass.

**AI brief.**
```text
Implement milestone M9 (tape-out boundary and handoff documentation) for synth-rs. Produce a capability/limitations matrix, a handoff checklist, and a gap analysis covering LEC, DFT/scan, low-power intent, CDC, physical design, extraction, signoff STA, IR/EM, and DRC/LVS. Include instructions to run an independent equivalence check (for example ABC cec or Yosys equiv) on emitted netlists and to record commands and raw results. Run the checklist on the examples, link every capability claim to executable evidence or mark it unverified, and ensure no document claims tape-out signoff. Do not add synthesis features, install software, or weaken any tests. Report created/edited files and exact check results.
```

---

### Phase 2 · M10 progressive benchmarking

The original curriculum concludes at M9. [M10.1–M10.10](M10.md)
extend it with a measurement contract, reproducible workload suite,
command timings and SAT workload analysis. Separate local candidate
checks from stage proofs and reconcile traces with ordinary reports.
Measure sweep phases and evaluate the effect of removing unused inputs
from candidate proofs. Preserve full-width replay and final verification.
Measure SAT propagation by clause width. Check specialized binary and
ternary watch handling against the original ordered query traces.
Test both changes on additional combinational and sequential workloads
with build order balanced across trials. Keep SAT budget exhaustion
distinct from a successful proof. Audit the archived evidence at handoff.
Compare proof-checked mappings over increasing request and payload widths.
Record runtime, peak memory, structural size and area, and keep failed
cases visible. Reuse the existing correctness requirements and retain
the [M9 production limits](m9/production-gaps.md).

### Phase 2 · M11 SAT scalability and proof convergence

[M11.1–4](M11.md) reproduce a passing and a blocked lowering proof,
inventory the reference and candidate encodings and isolate effects of
the proof boundary and decision hints. Preserve independent semantics,
witness replay and per-query budgets. Measure conflict origins,
fallback decisions and learned widths. Vary matching, nearby splits
and polarity separately. Check each experimental policy on a faulty
design before selecting a production change.

[M11.5–6](M11.md#m115--long-clause-propagation) isolate the cost of
long-clause propagation with a cached partner. Check stable work counts
across watch moves and backtracking. Measure unused learned capacity,
test first-UIP minimization with independent derivation checks and
compare searches at the original limits.

[M11.7–8](M11.md#m117--complementary-matches-and-decomposition)
compare polarity-aware matching, simulation and per-observable
decomposition. Resolve both blocked lowerings with one full query
each. Check counterexample replay, limits, mapping and simulation.

[M11.9–10](M11.md#m119--full-regression) compare the complete
16-workload suite with M10. Check the proof chain, replay simulations,
compare outputs and investigate short-clause overhead with alternating
trials. Archive the measurements and reconstruct the comparison offline.

### Phase 2 · M12 external RTL compatibility

[M12.1–2](M12.md) establish the selection criteria, evidence contract
and version-pinned corpus. Verify upstream provenance, licenses,
ordered file dependencies and reference elaboration. Distinguish
native results, smoke tests and adapted inputs.

[M12.3–4](M12.md#m123--native-compatibility-baseline) measure the
unmodified native flow, check successful mappings and reduce blockers.
Compare the first observed diagnostics with results after isolated
source edits. Maintain separate counts for smoke tests and adapted RTL.

[M12.5–6](M12.md#m125--directives-and-multiple-files) add file directives,
ordered source loading, explicit wire types and constant replication.
Measure the unmodified corpus again after each step.
[M12.7–8](M12.md#m127--clocked-processes-and-constant-expressions)
handle legacy clocked processes, reset order and constant `$clog2`.
Recover the bitmap multiplier proof under the original limits and
require all nine native mappings.

[M12.9–10](M12.md#m129--independent-verification) verify all nine
mappings with self-checking simulations and independent Yosys queries.
Seven count toward the six-design target. Record bounded assumptions
and preserve the 96-trial [regression handoff](M12.md#m1210--regression-and-handoff).

### Phase 2 · M13 generated hardware and constant expressions

[M13.1–3](M13.md) isolate blockers on the pinned M12 sources and add
constant arithmetic, empty padding and wire declaration assignments.
M13.4–6 resolve unpacked wires and static drivers across generate scopes.
M13.7–8 unroll blocking loops, balance independent bit sums and evaluate
selected diagnostics. M13.9–10 verify 12 original tops and preserve all
nine M12 mapping hashes and all 16 M11 regression mappings.

### Phase 2 · M14 initialization and reset semantics

[M14.1–2](M14.md) freeze the five remaining blockers and define the
post-reset observation boundary. Prove independence from arbitrary
power-up values using paired states and induction. Test the boundary
with a real output mismatch. [M14.3–4](M14.md#m143--typed-variable-initializers)
preserve typed initial values privately and lower both wildcard process
forms. [M14.5–6](M14.md#m145--update-priority-and-reset-recognition)
recognize reset priority and prove startup independence before publishing
a qualified candidate. [M14.7–10](M14.md#m147--arbiter) verify two new
mappings, reject unsafe startup and retain all previous mappings.

### Typed RTL implementation track

R0–R11 extend the frontend work of M1–M2. Follow
[IR_SPEC.md §§3.3–3.9](IR_SPEC.md#33-typed-rtl-ir) in order, using the
existing M4 equivalence engine, M7 memory checks and M14 reset proofs.
R0–R11 are implemented for the documented synthesis subset. See the
[comparison matrix and reproduction commands](TypedRTL.md). The native
path builds with Rust alone. R9 introduces the [optional slang dependency](../../synth-rs/crates/slang-sys/README.md).
R11 adds `$signed` and `$unsigned` with self-determined operand widths.
Continue with the [R12–R26 roadmap](#systemverilog-synthesis-roadmap).

```text
R0–R4   Define and validate the Rust-owned representation
R5–R7   Produce it from native Rust and lower it to WordNetlist
R8      Compare direct and shared native lowering
R9–R10  Import slang and compare both producers
R11     Extend the supported subset one feature at a time
```

For each AI brief, include the milestone's acceptance criteria and the
[briefing guidance](#7-briefing-an-ai-for-a-milestone-or-task). Record exact
commands, fixture names, results and remaining limits. Keep the direct native
path available as a reference through R8. The track adds no serialized IR
kind and requires no change to the default CLI.

#### R0 — Freeze the semantic contract

[Native reference, fixture matrix and open decisions](R0.md)

**Goal.** Agree on what each frontend resolves before hardware inference.

**What to build.** Use the existing §3.3–3.9 draft as the baseline. Map each
rule to its producer, validator or lowerer and a named positive or negative
fixture. Record direct native results for the migration corpus.

**Mental model.** Two producers can choose different IDs and still describe
the same behavior.

**Acceptance tests and evidence.** Trace the §3.8 accumulator from source
through typed operations to expected updates. Include carry, hold and
asynchronous reset. Record existing diagnostics for unsupported inputs.

**AI brief.** Review the Typed RTL contract, build the fixture matrix and
capture native reference results. Identify any underspecified semantics
before changing the compiler.

#### R1 — Design storage, types and constants

[Storage API and checks](../../synth-rs/crates/rtl-ir/README.md) ·
[Acceptance tests](../../synth-rs/crates/rtl-ir/tests/storage.rs)

**Goal.** Build a safe Rust representation independent of frontend lifetimes.

**What to build.** Create `rtl-ir` with design-local typed IDs, owned tables,
source spans, packed dimensions, unpacked bounds and exact two-state bits.

**Mental model.** A range determines how source indices map to stored bits.

**Acceptance tests and evidence.** Check both range directions, nested
dimensions, signed values wider than 64 bits and source byte offsets.
Reject invalid IDs, zero widths, overflow, malformed constants and X/Z.

**AI brief.** Implement the storage and type rules in §§2.1–2.2 and 3.4–3.5.
Test checked construction without importing either frontend.

#### R2 — Typed expressions, conversions and targets

[Expression and target API](../../synth-rs/crates/rtl-ir/README.md#r2-expressions-and-assignment-targets) ·
[Acceptance tests](../../synth-rs/crates/rtl-ir/tests/expressions.rs)

**Goal.** Make expression evaluation independent of source-language context.

**What to build.** Add the expression DAG, ordered conversion steps and
lvalues from §§3.5–3.6. Represent reads separately from write destinations.
Preserve the range, direction and stride of dynamic selections.

**Mental model.** Extending both inputs before an addition can preserve a
carry that extending the result would lose.

**Acceptance tests and evidence.** Check 255 + 1 at widths 8 and 9, mixed
signs, truncation, unsigned shift counts, concatenated writes and ascending
selects. Reject malformed conversion chains and unsafe index domains.

**AI brief.** Implement typed expression and target records with operator
checks. Demonstrate the carry example and a failing misplaced extension.

#### R3 — Instances, bindings and procedural behavior

[Hierarchy and process API](../../synth-rs/crates/rtl-ir/README.md#r3-hierarchy-and-processes) ·
[Hierarchy tests](../../synth-rs/crates/rtl-ir/tests/hierarchy.rs) ·
[Process tests](../../synth-rs/crates/rtl-ir/tests/process.rs)

**Goal.** Describe specialized RTL while retaining execution order.

**What to build.** Add instance ownership, ordered ports, directional
bindings, continuous drivers, initializers, process events and statement
trees. Keep blocking and nonblocking assignments distinct.

**Mental model.** A process describes updates. Hardware inference decides
which storage and control logic implements them.

**Acceptance tests and evidence.** Construct two instances of one module
at different widths. Check both port conversion directions, ordered case
arms, absent branches, event order and initializer provenance.

**AI brief.** Implement §§3.4 and 3.6 records. Build hierarchical and
procedural fixtures without inferring registers or flattening instances.

#### R4 — Builder, validator and deterministic dump

[Publication API and validation order](../../synth-rs/crates/rtl-ir/README.md#r4-validation-and-diagnostic-dumps) ·
[Malformed designs](../../synth-rs/crates/rtl-ir/src/invalid.rs) ·
[Publication tests](../../synth-rs/crates/rtl-ir/tests/publication.rs) ·
[Golden accumulator](../../synth-rs/crates/rtl-ir/tests/golden/accumulator.rtl)

**Goal.** Make a validated design the entry point to shared lowering.

**What to build.** Finish the checked builder and whole-design validator.
Expose immutable validated data and a stable diagnostic dump per §§3.7–3.8.

**Mental model.** Well-formed records can still form an invalid design.

**Acceptance tests and evidence.** Rebuild the same fixture twice and
compare dumps. Inject dangling IDs, cyclic expressions, illegal cross-scope
reads, duplicate bindings and mistyped assignments. Check diagnostics and
ensure no invalid design reaches lowering.

**AI brief.** Validate all tables and relationships, test malformed designs
and produce a golden accumulator dump independent of allocation addresses.

#### R5 — Native Rust producer

[Producer API and R0 comparison](../../synth-rs/crates/elaborate/README.md#r5-native-typed-rtl-producer) ·
[Dump example](../../synth-rs/crates/elaborate/examples/typed_rtl.rs) ·
[Acceptance tests](../../synth-rs/crates/elaborate/tests/typed.rs)

**Goal.** Emit Typed RTL from the existing native AST.

**What to build.** Reuse `elaborate` scope, constant and width analysis.
Resolve overrides, expand generate constructs and supported loops, and
translate each specialized instance with explicit conversions and spans.

**Mental model.** Each specialization resolves its own types and bindings.

**Acceptance tests and evidence.** Drop the input buffers and AST before
validating and dumping the design. Check parameter shadowing, distinct
generate iterations, expansion limits and preservation of every driver.

**AI brief.** Add a native Typed RTL producer alongside direct elaboration.
Run the R0 fixtures and explain any differences in resolved types or errors.

#### R6 — Shared combinational lowering

[R6–R7 implementation and API](../../synth-rs/crates/rtl-lower/README.md) ·
[Regression tests](../../synth-rs/crates/rtl-lower/tests/migration.rs)

**Goal.** Produce a validated flat `ir::WordNetlist` for combinational RTL.

**What to build.** Create `rtl-lower`. Flatten hierarchy, apply bindings,
lower conversions and continuous assignments, evaluate blocking writes in
order and merge branches. Retain source and bit correspondence.

**Mental model.** A shared read expression can have different values before
and after a blocking assignment.

**Acceptance tests and evidence.** Check `x=a; y=x; x=b;` gives `y=a` and
`x=b`. Compare emitted hardware with source in Icarus. Reject incomplete
assignments, competing drivers, undriven reads and combinational cycles.

**AI brief.** Lower validated combinational designs under §§4.2–4.5. Exercise
hierarchy and partial writes. Reject unsupported processes explicitly.

#### R7 — Shared state, reset and memory inference

**Goal.** Preserve register updates and the existing startup contract.

**What to build.** Infer clocks, resets, enables and the §4.1 synchronous
memory pattern. Retain initializer obligations privately and apply the
[section 9.12 reset proof](IR_SPEC.md#912-m14-reset-qualified-synthesis)
before publishing qualified results.

**Mental model.** All nonblocking reads see pre-edge state. The last
executed write wins, and an unwritten register holds.

**Acceptance tests and evidence.** Test register swaps, priority, both
asynchronous event orders and old-data memory collisions. Run the memory
miter and M14 positive and negative cases. Block publication on missing
qualification, unsafe startup or inconclusive proof.

**AI brief.** Implement stateful lowering with the M7 and M14 obligations.
Report state mappings, reset assumptions, simulation traces and proof results.

#### R8 — Native migration equivalence

[Boundary comparison](../../synth-rs/crates/passes/src/equiv/migration.rs) ·
[R8 and R10 harness](../../synth-rs/benchmarks/r0/parity.py)

**Goal.** Establish that introducing Typed RTL preserves native behavior
before adding a second producer.

**What to build.** Run direct and shared lowering on the same native inputs.
Match ports and state bits explicitly, then compare the Boolean boundaries
under §8.3. Retain independent source simulation.

**Mental model.** A proof covers the matched boundary and stated assumptions.

**Acceptance tests and evidence.** Run the R0 corpus, existing regressions
and negative cases. Require UNSAT for each required mismatch query. Show
that a deliberately changed update yields a replayable counterexample.
Missing correspondence, timeout or unknown blocks a parity claim.

**AI brief.** Build the direct-versus-shared regression harness and report
each comparison, rejection and assumption. Keep failures reproducible.

#### R9 — Optional slang producer

[Pinned build and lifetime](../../synth-rs/crates/slang-sys/README.md) ·
[Safe Rust importer](../../synth-rs/crates/slang-frontend/src/lib.rs)

**Goal.** Feed slang's elaborated design into the same Rust validator.

**What to build.** Pin slang, isolate the C++ adapter and unsafe bindings in
`slang-sys`, and implement the safe `slang-frontend` importer. Transfer
resolved types, conversions, events, targets, spans and diagnostics into
Rust-owned records. Keep hardware inference in `rtl-lower`.

**Mental model.** The lifetime of a compiled C++ design ends at import.

**Acceptance tests and evidence.** Build with and without slang. Start with
`and_gate.sv`, then exercise hierarchy and the accumulator. Destroy the
compilation before validation and lowering. Check invalid handles, compile
errors and unsupported constructs without publishing partial results.

**AI brief.** Implement the optional importer via a thin FFI adapter. Record
the pinned revision, build commands, supported subset and lifetime tests.

#### R10 — Cross-frontend regression

[Per-fixture results](TypedRTL.md#regression-matrix)

**Goal.** Detect semantic differences between native and slang elaboration.

**What to build.** Extend R8 to compare both producers on their common
subset using identical tops, inputs and parameters. Track unsupported cases
separately from successful comparisons.

**Mental model.** Both paths can agree on the same shared lowering bug.

**Acceptance tests and evidence.** Run §3.9 fixtures through both paths,
compare mapped state and output functions with SAT, and run independent
Icarus checks against original RTL. Report exclusions and counterexamples.
Neither equal dumps nor skipped cases count as proofs.

**AI brief.** Publish a per-fixture comparison matrix covering frontend
acceptance, lowering, simulation, proof scope and results.

#### R11 — Extend language coverage

[Sign casts and independent expectations](TypedRTL.md#r11-sign-casts)

**Goal.** Add one justified synthesizable construct at a time.

**What to build.** Select a concrete failing RTL example, such as a packed
struct field access. Specify layout, conversions, legal targets and rejection
rules. Update the IR contract and affected producers, validator and lowering
together. Keep unsupported paths explicit.

**Mental model.** Parser acceptance alone says nothing about hardware support.

**Acceptance tests and evidence.** Show the original failure, positive and
negative fixtures, source simulation and applicable equivalence proofs.
Rerun R8 and R10 for their supported subsets and document remaining gaps.

**AI brief.** Implement one scoped extension with its contract, evidence and
regression results. Preserve the two-state and reset policies.

### SystemVerilog synthesis roadmap

**R12–R26 are implemented for [sv2-1.0](../../synth-rs/benchmarks/r26/README.md).** See the
[coverage report](../../synth-rs/benchmarks/r12/report.md).
The goal is full coverage of a published SystemVerilog RTL synthesis
profile for ASIC standard cells. A designer should be able to supply a
project file list, select a top, specialize it and verify the mapped result
without rewriting supported RTL. Section 9 records the current hardware
limits. Track additional hardware models separately so that a passing
two-state test never implies four-state or electrical equivalence.

| Milestones | Deliverable |
| --- | --- |
| R12–R14 | Reproducible project builds, packages and specialization |
| R15–R18 | Typed data, expressions and procedural logic |
| R19–R21 | Reusable RTL blocks and structured connections |
| R22–R24 | Memory, state and explicit value semantics |
| R25–R26 | External designs and a versioned support statement |

Use **slang first** for broader language coverage. Keep the C++ adapter
limited to exporting elaborated facts and diagnostics. Rust owns validation,
hardware inference, optimization and proofs. Preserve the Rust-only build
and the direct CLI default. Record native support per feature and keep
[the R8 and R10 comparisons](TypedRTL.md) green wherever the paths overlap.

**Evidence required at every step.** Start with a failing example. Specify
semantics in [IR_SPEC.md](IR_SPEC.md) before extending a layer and follow
its versioning rules. Add positive, boundary and rejection tests with source
locations. Run both build configurations. For each new hardware behavior,
simulate source and emitted RTL against independent expectations using
Icarus or a documented alternative that accepts the source. Compare mapped
outputs and state updates with an independently specified reference using
M4. Use M7 and M14 where applicable. Record assumptions, tool versions,
commands and counterexamples. A missing reference, skipped test, timeout
or unknown result leaves the corresponding claim open.

#### R12 — Synthesis coverage matrix

[Runner and proof scope](../../synth-rs/benchmarks/r12/README.md) ·
[Machine-readable inventory](../../synth-rs/benchmarks/r12/matrix.json)

**Goal.** Make the remaining work measurable.

**What to build.** Select a SystemVerilog edition and inventory its RTL
constructs and combinations. Give each row a fixture, expected behavior,
frontend, implementation milestone and explicit exclusions. Record separate
results for elaboration, import, validation, lowering, mapping, simulation
and proof.

**Mental model.** A source file can elaborate successfully and still fail
hardware inference.

**Acceptance tests and evidence.** Reproduce the [R11 baseline](TypedRTL.md#reproduce).
Include a passing sign cast, a packed field that fails import and an unsafe
startup that fails proof. Make a deliberate regression fail CI. Keep
unsupported and untested rows visible in the totals.

**AI brief.** Build a machine-readable matrix and generate a readable
report from actual runs. Identify the first failing stage for each gap.

#### R13 — Multi-file compilation and preprocessing

[Project fixture and evidence](../../synth-rs/benchmarks/r13/README.md) ·
[CLI options](../../synth-rs/README.md#selecting-a-frontend)

**Goal.** Compile an ordered SystemVerilog project through optional slang.

**What to build.** Carry files, compilation-unit boundaries, include paths,
defines, language mode and top selection through the CLI and FFI. Use
slang's preprocessor. Preserve file identities, include chains and macro
expansion locations in Rust diagnostics.

**Mental model.** Source order and compilation-unit scope are build inputs.

**Acceptance tests and evidence.** Compile a guarded header twice, vary a
define that changes bus width and test macro isolation across units. Check
nested includes, missing files, recursive includes and ambiguous tops.
Rebuild from the recorded inputs and compare results.

**AI brief.** Extend the single-buffer API while preserving ownership checks
and existing single-file commands. Publish a reproducible project fixture.

#### R14 — Packages, constants and specialization

[Specialization traces and tests](../../synth-rs/benchmarks/r14/README.md) ·
[CLI overrides](../../synth-rs/README.md#selecting-a-frontend)

**Goal.** Resolve reusable definitions before allocating hardware.

**What to build.** Import package-qualified names, explicit and wildcard
imports, typedefs, value and type parameters, constant functions and array
queries. Extend generate scopes and parameter overrides while preserving
instance paths and elaboration limits.

**Mental model.** Two instances of one module can have different types and
different hardware.

**Acceptance tests and evidence.** Instantiate a package-defined block at
two widths. Check nested generate selection, a single-entry depth and
a non-power-of-two depth. Diagnose ambiguous imports, dependency cycles,
invalid overrides and runaway expansion.

**AI brief.** Trace each specialized constant, type and generated binding
to its source. Compare with explicitly expanded instances.

#### R15 — Packed types and assignment patterns

[Packet layout, proofs and simulations](../../synth-rs/benchmarks/r15/README.md) ·
[Packed semantics](IR_SPEC.md#r15-packed-aggregates-and-integral-casts)

**Goal.** Preserve exact bit layout through typed aggregate operations.

**What to build.** Specify enums, packed structs, equal-width packed unions,
multidimensional packed arrays, field reads and writes, explicit type casts
and positional, named and default assignment patterns.

**Mental model.** Layout determines which bits a field selects. Its type
determines how an expression extends those bits.

**Acceptance tests and evidence.** Round-trip a nested packet through a
flat vector. Check both range directions, signed fields, union aliases and
enum encodings. Reject incompatible widths, duplicate keys and conflicting
overlapping drivers.

**AI brief.** Publish the bit layout and prove field operations against
handwritten slices, including a deliberately reversed field.

#### R16 — Fixed arrays and indexed access

[Array layout, cell counts and simulation](../../synth-rs/benchmarks/r16/README.md) ·
[Bounds and lowering rules](IR_SPEC.md#r16-fixed-arrays-and-runtime-selectors)

**Goal.** Lower fixed-size data structures with runtime selectors.

**What to build.** Add multidimensional unpacked arrays, array ports,
whole-array copies, dynamic bit writes and indexed part selects with
constant widths. Specify bounds, offset normalization and write priority.
Require proof of in-range access wherever the two-state result depends on it.

**Mental model.** A runtime index becomes selection or write-enable logic.

**Acceptance tests and evidence.** Exercise both ends of ascending and
descending ranges, overlapping writes, signed indices and a depth of five.
Compare guarded accesses with explicit muxes. Reject unsafe reads and
variable-width slices.

**AI brief.** Lower one dimension at a time and report generated cell
counts. Keep memory candidates identifiable for R22.

#### R17 — Expression and operator coverage

[Implementation, limits and evidence](../../synth-rs/benchmarks/r17/README.md)

**Goal.** Close expression gaps across the entire synthesis pipeline.

**What to build.** Use R12 to prioritize missing casts, reductions,
replication, streaming concatenations, shifts, comparisons and arithmetic.
Specify intermediate widths, signedness, overflow and exceptional operands.
Cover division, remainder and exponentiation with explicit resource limits.

**Mental model.** An intermediate truncation can change every later result.

**Acceptance tests and evidence.** Exhaust small mixed-width operands and
check wider boundary vectors. Include shifts beyond the width, negative
division, minimum signed values and possible zero divisors. Reject undefined
or over-budget operations with a diagnostic.

**AI brief.** Add one operator family per change. Trace it through constant
evaluation, word lowering, bit blasting, emission, mapping and proof.

#### R18 — Procedural control flow

[Implementation, limits and evidence](../../synth-rs/benchmarks/r18/README.md)

**Goal.** Preserve execution order in bounded procedural RTL.

**What to build.** Extend block scopes, temporaries, bounded loops,
`foreach`, `break`, `continue`, nested decisions and case variants.
Define checks for `unique`, `unique0` and `priority` before exploiting
any exclusivity or completeness assumptions.

**Mental model.** Each path has its own current values and pending updates.

**Acceptance tests and evidence.** Compare a priority encoder and a loop
with early exit against expanded code. Test zero iterations, overlapping
arms, missing matches, repeated writes and incomplete assignments.
Reject loops without a proven finite elaboration bound.

**AI brief.** Extend ordered process evaluation and demonstrate that an
invalid decision qualifier cannot silently change optimized hardware.

#### R19 — Synthesizable functions and tasks

[Implementation, limits and evidence](../../synth-rs/benchmarks/r19/README.md)

**Goal.** Reuse procedural logic without losing call semantics.

**What to build.** Support automatic functions and zero-time tasks with
local variables, early return and checked input, output and inout argument
copying. Specify evaluation order, side effects and expansion limits.

**Mental model.** Each automatic call owns its locals. Output arguments
can update the caller when the call returns.

**Acceptance tests and evidence.** Compare nested calls and repeated calls
with expanded RTL. Exercise output copy-back and early returns. Diagnose
ambiguous aliases, unsupported static state, timing controls and recursion
without a proven bound.

**AI brief.** Preserve call-site diagnostics and demonstrate independent
locals across two calls in one process.

#### R20 — Interfaces and modports

[R20 evidence](../../synth-rs/benchmarks/r20/channels.sv) · [Compatibility and results](../../synth-rs/benchmarks/r26/compatibility.md)

**Goal.** Connect reusable blocks through statically elaborated interfaces.

**What to build.** Resolve parameterized interface instances, modport
directions, arrays of interfaces and nested member paths. Flatten members
with instance-qualified names and retain source-to-port correspondence.

**Mental model.** A modport constrains access to the same underlying signals.

**Acceptance tests and evidence.** Compare two ready/valid channels with
a flat reference under stalls and reset. Reject illegal writes through
input views, conflicting drivers and virtual interfaces.

**AI brief.** Export resolved member bindings and validate ownership in
Rust before flattening. Show a trace from each port back to its declaration.

#### R21 — Module connectivity and primitives

[R21 evidence](../../synth-rs/benchmarks/r21/wiring.sv) · [Compatibility and results](../../synth-rs/benchmarks/r26/compatibility.md)

**Goal.** Elaborate common structural RTL without losing connectivity.

**What to build.** Cover positional, named, implicit and wildcard bindings,
instance arrays, explicit open outputs and supported single-driver gate
primitives. Define width adaptation and net ownership at each boundary.

**Mental model.** Each connection must resolve to a specific driver and load.

**Acceptance tests and evidence.** Compare a generated gate array and a
mixed-style hierarchy with explicit wiring. Test shadowed names, reversed
ranges and open outputs. Reject dangling required inputs, implicit tie-offs,
unsupported strengths and resolved buses.

**AI brief.** Publish a connectivity map and verify each supported primitive
against its truth table.

#### R22 — ROM and RAM inference

[R22 evidence](../../synth-rs/benchmarks/r22/store.sv) · [Compatibility and results](../../synth-rs/benchmarks/r26/compatibility.md)

**Goal.** Extend M7 to realistic storage patterns.

**What to build.** Add constant ROMs, reproducible initialization files,
asynchronous and synchronous reads, byte enables and multiple ports in
separate increments. Define read latency, write priority and same-address
behavior for each admitted pattern. Bound standard-cell expansion.

**Mental model.** Collision behavior is part of a memory's interface.

**Acceptance tests and evidence.** Compare small memories with explicit
register arrays. Cover masked writes, holds, read-first, write-first and
no-change behavior. Exercise every port collision and reject ambiguous
writes, malformed images and unsupported clock combinations.

**AI brief.** Extend the memory miter per pattern and report address,
lane and state correspondence. Apply M14 to any startup dependency.

#### R23 — Sequential templates and clock domains

[R23 evidence](../../synth-rs/benchmarks/r23/domains.sv) · [Compatibility and results](../../synth-rs/benchmarks/r26/compatibility.md)

**Goal.** Expand register inference while preserving reset and clock identity.

**What to build.** Cover additional enable, set, clear and reset priorities.
Track independent explicit clocks through hierarchy. Define event schedules,
simultaneous edges, asynchronous controls and per-domain startup assumptions
before accepting designs with multiple clocks.

**Mental model.** An inactive domain holds state unless an asynchronous
control applies.

**Acceptance tests and evidence.** Exercise each edge alone and coincident
edges, reset assertion between edges and release in different orders.
Compare next-state functions per event. Block ambiguous event controls,
unproved startup and unsupported cell mappings.

**AI brief.** Extend the sequential reference model and report the exact
event assumptions. Keep physical clock-domain crossing safety outside the
functional proof claim.

#### R24 — Unknowns, wildcards and synthesis directives

[R24 evidence](../../synth-rs/benchmarks/r24/decode.sv) · [Compatibility and results](../../synth-rs/benchmarks/r26/compatibility.md)

**Goal.** Define when additional source constructs preserve a two-state
hardware result.

**What to build.** Distinguish wildcard masks from unknown data. Specify
case matching, equality variants, unreachable branches, synthesis attributes
and translation guards. Require explicit proof obligations for any discarded
behavior. Track four-state simulation separately.

**Mental model.** An unknown data bit and a pattern position excluded from
comparison have different meanings.

**Acceptance tests and evidence.** Exhaust masked decoders with overlapping
patterns. Compare with a four-state simulator on unknown inputs and record
the domain of agreement. Reject observable unknowns, unsupported directives
and unproved don't-care assumptions.

**AI brief.** Document the value model per construct and include a failing
example where replacing an unknown with zero changes an output.

#### R25 — External project qualification

[R25 evidence](../../synth-rs/benchmarks/r25/README.md) · [Compatibility and results](../../synth-rs/benchmarks/r26/compatibility.md)

**Goal.** Test feature combinations in unmodified, reusable SystemVerilog RTL.

**What to build.** Pin redistributable projects covering a package-based
datapath, interface-based interconnect, FIFO and processor subsystem. Record
licenses, revisions, file lists, defines, tops, parameter sets, clocks,
resets and target libraries.

**Mental model.** A feature can pass in isolation and fail at a module boundary.

**Acceptance tests and evidence.** Run clean builds, independent source
simulation, mapped simulation and equivalence checks. Report per-design
failures, resource usage, cell counts and proof scope. Reduce each new
failure to a permanent regression and rerun the original project.

**AI brief.** Publish reproducible commands and results for every selected
configuration, including failures and any excluded configurations.

#### R26 — Profile completion and release checks

[R26 evidence](../../synth-rs/benchmarks/r26/README.md) · [Compatibility and results](../../synth-rs/benchmarks/r26/compatibility.md)

**Goal.** Make the synthesis support claim independently reproducible.

**What to build.** Version the R12 matrix, CLI examples and compatibility
report. Link every supported row to its contract, fixtures and evidence.
List frontend differences, resource ceilings and remaining exclusions.

**Mental model.** A support claim applies to a named profile and its tested
combinations.

**Acceptance tests and evidence.** Require every in-profile row and required
R25 configuration to pass from a clean checkout. Check both feature builds,
negative diagnostics and all prior regressions. Fail the release check on
missing evidence, newly skipped cases or unexplained scope reductions.

**AI brief.** Audit the matrix against the original inventory. Publish
coverage counts and open gaps, and assign follow-up milestones for excluded
hardware models before expanding the profile.

#### R27 — Interface expressions, bidirectional ports and resolved nets

[Implementation and tests](../../synth-rs/benchmarks/r27/README.md) · [IR contract](IR_SPEC.md#r27-interface-expressions-and-resolved-connections)

**Status.** Implemented in the optional slang frontend outside sv2-1.0.
Direct source simulation remains open for computed modport expressions
and shared wired modports. Both have flat reference proofs and mapped tests.

**Goal.** Allow connected modules to contribute to and read a common
binary bus while preserving single-driver hardware after lowering.

**What to build.** Resolve explicit input expressions and output aliases.
Separate internal inout contributions from readback. Preserve the declared
width and resolution function across hierarchy. Reject floating nets,
ordinary wire conflicts, unsupported electrical models and feedback.

**Acceptance tests and evidence.** Exercise OR and AND resolution,
two-way member access, aliases and nested passive taps. Compare flat
references by SAT, exhaust binary inputs through mapping and distinguish
direct source simulation from reference simulation.

#### R28 — RAM macros, independent port clocks and per-domain startup

[Commands and evidence](../../synth-rs/benchmarks/r28/README.md) · [IR contract](IR_SPEC.md#r28-independent-memory-ports-and-domain-startup)

**Status.** Implemented for the binary read-first wrapper, one educational
4×8 macro and fully synchronously reset domains. IR 0.3 records both clocks.

**Goal.** Preserve the read and write sampling events and establish when
initialized RTL can safely use arbitrary power-up state.

**Acceptance tests and evidence.** Check port clocks, all 40 state bits
of the macro model, colliding reads and writes and all edge subsets.
Prove reset coverage for each declared domain and reject missing or
contradictory assumptions. Exercise independent source and emitted
simulation and retain the startup contract through mapping.

#### R29 — Four-state observability, directives, strengths and timing

[Commands and evidence](../../synth-rs/benchmarks/r29/README.md) · [IR contract](IR_SPEC.md#r29-settled-combinational-observations)

**Status.** Implemented for opt-in settled observations of single-driver
structural logic through slang. IR 0.3 stays binary.

**Goal.** Prove that discarded unknown literal positions cannot affect the
settled result. Limit delay and strength handling to circuits where they
cannot change that result. Preserve the observation assumptions on export.

**Acceptance tests and evidence.** Exhaust small AND/OR literal masks,
check a flat reference by SAT and compare timed source and emitted circuits
after propagation. Demonstrate disagreement before settling. Reject visible
unknowns, contention, feedback, sequential sampling and unsafe directives.

#### R30 — Processor and target library qualification

**Goal.** Qualify a complete processor core and additional target libraries,
including the missing register cells. Keep the sv2-1.0 baseline reproducible.

**Implementation.** [R30](../../synth-rs/benchmarks/r30/README.md) uses a
single-cycle RV32I core with external instruction and data buses, a host trap
interface and 1,024 bits of architectural state. Build two synthetic targets
with different combinational cell sets and matching register models.

**Acceptance tests and evidence.** Require UNSAT for bitblast, AIG and
two-input mapping on both targets. Also record four-input mapping results
and any additional SAT budget. Replay a 284-cycle architectural trace
against source, word, bit and mapped simulation. Check 277 retirements,
seven traps, register writes, memory lanes and both outcomes of all branch
conditions. Map accumulator, ordering and bank through native and slang on
both targets. Keep all six missing-register diagnostics on the stock library.

#### R31 — Pinned Ibex synthesis baseline and regressions

[Offline inputs, commands and results](../../synth-rs/benchmarks/r31/README.md)

**Goal.** Establish which parts of the R25 Ibex revision pass the slang
flow. Record reproducible failures on the unmodified core and isolated
modules. The first R31 failure was the controller directive. R32 advances
the core to the compound assignment in the compressed decoder.

**Acceptance tests and evidence.** Verify the archived sources and run
Verilator lint on the default core. For the CSR, writeback and decoder
blocks, require SAT equivalence through the R30 extended target and
compare all outputs for 512 vectors per block in source, word, bit and
mapped simulation. Track five expected failures. R32 promotes the
controller fixture to a positive test and retains three negative fixtures.
When fixing a fixture, check the original top again before changing the
expected result.

#### R32 — Synthesis directives in inactive preprocessor branches

**Goal.** Respect conditional compilation when checking synthesis markers
in direct buffers. Keep the active R24 and R29 restrictions and original
diagnostic locations.

**Acceptance tests and evidence.** Use [slang preprocessing](IR_SPEC.md#r32-inactive-preprocessor-branches)
with the same defines, includes, language version and compilation units as
the actual import. Check nested branches, macro changes, include files,
CRLF offsets and active negative controls. Require the [controller reduction](../../synth-rs/benchmarks/r31/README.md#r32-controller-guard)
to pass through mapping with `SYNTHESIS` defined and reject the active
marker without that definition. Rerun the pinned core and match the next
failure at `ibex_compressed_decoder.sv:654`.

#### R34 — Integral membership expressions and ranges

**Goal.** Synthesize the Ibex fetch-stage `inside` expression and bounded
or one-sided integral ranges through the [slang path](IR_SPEC.md#r34-integral-membership-expressions).

**Acceptance tests and evidence.** Prove equivalence to explicit comparisons,
including signed, open, reversed and large intervals. Check wildcard masks,
reject nonbinary bounds and enforce the member budget. Exercise all 512
inputs of the [range fixture](../../synth-rs/benchmarks/r31/README.md#r34-membership-expressions)
through mapped simulation. The core then reached `ibex_controller.sv:865`.

#### R36 — Runtime labels in qualified cases

**Goal.** Support expression labels in slang `unique`, `unique0` and
`priority` cases under the [R36 proof rules](IR_SPEC.md#r36-runtime-case-labels).

**Acceptance tests and evidence.** Compare grouped labels, blocking updates,
clocked feedback and first-match priority against independent circuits.
Reject overlap, missing coverage and exhausted proof budgets. Map the
[pinned Ibex branch predictor](../../synth-rs/benchmarks/r31/README.md#r36-runtime-case-labels)
and compare all outputs over 512 samples. Preserve the standalone ALU
overlap diagnostic and reduce the next core failure at `ibex_cs_registers.sv:1747`.

#### R37 — Guarded indices during loop unrolling

**Goal.** Resolve [constant iteration guards](IR_SPEC.md#r37-guarded-loop-indices)
before constructing typed reads and writes in the slang frontend.

**Acceptance tests and evidence.** Prove guarded reads, writes, nested
loops and else branches against independent circuits. Preserve bounds
errors on live and runtime-guarded invalid indices. Exercise all 256
inputs of the [guarded write](../../synth-rs/benchmarks/r31/README.md#r37-guarded-loop-indices)
through mapped simulation. Reproduce the next Ibex core failure with
a generated asynchronous reset at `ibex_id_stage.sv:453`.

#### R38 — Independent register lanes and per-lane resets

**Goal.** Infer [disjoint clocked lanes](IR_SPEC.md#r38-independent-register-lanes)
from static packed slices and flattened array elements.

**Acceptance tests and evidence.** Check independent enables, clock edges,
simultaneous reads of old Q, both reset polarities and distinct reset values.
Reject conflicting drivers, gaps and incomplete asynchronous resets.
Qualify the [Ibex fetch FIFO](../../synth-rs/benchmarks/r31/README.md#r38-independent-register-lanes)
with both values of `ResetAll` through mapping and simulation. Track the
next core failure at `ibex_id_stage.sv:907`.

#### R39 — Path-sensitive case verification

**Goal.** Prove qualified case exclusion and coverage under the
[conditions that execute the case](IR_SPEC.md#r39-path-sensitive-case-checks).

**Acceptance tests and evidence.** Verify then, else, nested arm and default
paths, blocking updates, early returns and extracted resets. Replay reachable
violations with arm locations. Check all 16 inputs of the
[guarded fixture](../../synth-rs/benchmarks/r31/README.md#r39-path-sensitive-case-checks)
through mapped simulation. Preserve the Ibex overlap diagnostic under
arbitrary register states and reduce it to replicated decode registers.

#### R40 — Sequential invariants for replicated registers

**Goal.** Prove [validity-guarded equality](IR_SPEC.md#r40-sequential-case-invariants)
after an explicit asynchronous startup reset. Retain arbitrary-state
checking by default.

**Acceptance tests and evidence.** Synthesize the [pinned Ibex core](../../synth-rs/benchmarks/r31/README.md#r40-sequential-case-invariants)
unchanged through word export with `-case-reset rst_ni low`. Require the
induction report and Icarus elaboration. Keep the unqualified overlap
diagnostic. Map and simulate the reduction. Reject broken reset, load,
edge, guard and label variants and enforce the proof budget.

#### R41 — Partitioned bitblast equivalence

**Goal.** Prove large word-to-bit lowerings using [compositional SAT checks](IR_SPEC.md#r41-partitioned-word-to-bit-equivalence)
with a single cumulative search budget.

**Acceptance tests and evidence.** Check every signal bit and the full
register boundary against independent word semantics. Inject faults into
internal logic, outputs and register pins. Test correlated inputs that
produce a spurious local counterexample. Enforce shared limits and keep
failed candidates private. Require the [pinned Ibex core](../../synth-rs/benchmarks/r31/README.md#r41-partitioned-bitblast-proof)
to pass bitblast with default limits and elaborate its bit export in Icarus.

#### R42 — Scalable AIG construction and equivalence

**Goal.** Prove [bit-to-AIG equivalence](IR_SPEC.md#r42-partitioned-bit-to-aig-equivalence)
through constant folding, structural sharing and removal of dead logic.

**Acceptance tests and evidence.** Check the compacted graph against every
live definition and the complete port and register boundary. Inject logic
and pin faults, replay counterexamples and enforce cumulative SAT limits.
Require both `aig` and an explicit `equiv` to prove the [pinned Ibex core](../../synth-rs/benchmarks/r31/README.md#r42-partitioned-aig-proof)
under default limits. Preserve the startup contract in the AIG export and
elaborate it with Icarus.

#### R43 — Full-core technology mapping and equivalence

**Goal.** Map the reset-qualified Ibex core to the R30 extended library.
Use [verified miter reduction](IR_SPEC.md#r43-verified-miter-reduction) to
scale the cover proof and the independent bit-to-mapped comparison.

**Acceptance tests and evidence.** Require `techmap 2` and a fresh `equiv`
to prove the [pinned core](../../synth-rs/benchmarks/r31/README.md#r43-mapped-core-proof)
under default limits. Check every register pin and output. Preserve the
reset contract in mapped Verilog and elaborate it with the library models.
Exercise binary truth tables, replay an incorrect register connection and
test cumulative limits across reduction and final SAT search.

#### R44 — Full-core differential simulation

**Goal.** Run the pinned default Ibex source and compare its complete
output interface with the word, bit, AIG and mapped Verilog exports.

**Acceptance tests and evidence.** Record [512 cycles of source execution](../../synth-rs/benchmarks/r31/README.md#r44-full-core-differential-simulation)
with an external register file and memory responses. Require boot,
instruction and data stalls, arithmetic results, stores, loads, timer
handler execution, debug entry and reset recovery. Replay identical
input samples in Icarus. Check all 467 output bits at every sample,
including idle values. Reject unknowns, missing samples and mismatches.
Document the initial values chosen for unreset state separately from
the R40 startup reset assumption.

#### R45 — Seeded full-core differential simulation

**Goal.** Vary programs, instruction and data response timing, grant
stalls and interrupt schedules in the [pinned Ibex regression](../../synth-rs/benchmarks/r31/README.md#r45-seeded-full-core-simulation).

**Acceptance tests and evidence.** Keep the R44 directed test and run
four reproducible 512-cycle programs. Check the source trace against
calculated register writes, memory transactions, bus schedules and
two timer handler executions per seed. Replay each trace against all
four exports with fresh simulator state. Require every output bit to
match on every cycle. Report the seed and support reproducing individual
cases with `--core-seed`.

#### R46 — Ibex configuration matrix

**Goal.** Qualify parameterized instances of the pinned Ibex core with
the same [comparison boundary](IR_SPEC.md#r40-sequential-case-invariants)
and startup assumptions as the default. Support instruction copies with
matching asynchronous resets in the validity proof.

**Acceptance tests and evidence.** Run the [configuration matrix](../../synth-rs/benchmarks/r31/README.md#r46-ibex-configuration-matrix)
through synthesis, bitblast, AIG construction, mapping and fresh equivalence
checks. For each row compare all four exports with a parameter-matched
source run. Exercise the RV32E illegal-register trap. Check state counts,
initialization and reset contracts by configuration. Reject mismatched
reset values in the induction tests. Record unsupported configurations with precise
diagnostics.

#### R47 — Disjoint combinational drivers and Ibex PMP

**Goal.** Support packed words whose fields have different combinational
writers. Include continuous assignments and generated processes using
the [lane ownership rules](IR_SPEC.md#r47-combinational-lane-ownership).

**Acceptance tests and evidence.** Prove small mixed and procedural
examples equivalent to flat expressions. Reject overlapping ownership,
missing assignments, read-before-write, undriven reads and combinational
loops. Run the [PMP configuration](../../synth-rs/benchmarks/r31/README.md#r47-physical-memory-protection)
through the R46 proof and simulation checks. Require configuration readback,
an exception vector fetch and no data bus request for the denied load.
R48 addresses the disabled multiply/divide configuration.

#### R48 — Unused undriven data and Ibex without multiply/divide

**Goal.** Remove undriven data from the typed lowering only when its
dependencies cannot reach a port, state input or case proof. Follow
[constant selectors](IR_SPEC.md#r48-undriven-data) across instance
boundaries without assigning a value to an undriven signal.

**Acceptance tests and evidence.** Compare native and slang examples
against a fully driven reference. Reject live and dynamically selected
undriven data, including register controls and runtime case obligations.
Keep cycle, multiple-driver and public netlist validation checks.
Run the [no-M configuration](../../synth-rs/benchmarks/r31/README.md#r48-ibex-without-multiply-or-divide)
through mapping and both equivalence rechecks without `-case-reset`.
Compare all four exports with the source and require an illegal multiply
to trap without a destination write.

#### R49 — Compound assignments in the slang frontend

**Goal.** Generalize compound subtraction to the twelve integral
[compound assignments](IR_SPEC.md#r49-compound-assignments) on named
variables. Preserve the conversions and blocking order of each update.

**Acceptance tests and evidence.** Compare each operator with an explicit
read, operation and write. Reject uninitialized reads, unproven divisors,
selected targets and timed assignments. Run the [compound and Ibex mask
fixtures](../../synth-rs/benchmarks/r31/README.md#r49-compound-assignments)
through all four stage proofs and source differential simulation. R50
covers the array initializer after the mask updates in both RV32B variants.

#### R50 — Fixed unpacked array assignment patterns

**Goal.** Import [fixed unpacked array patterns](IR_SPEC.md#r50-fixed-unpacked-array-patterns)
in the slang frontend using the existing R16 layout. Preserve element
conversions and declaration order for both index directions.

**Acceptance tests and evidence.** Compare positional, keyed, defaulted,
nested and replicated values with explicit packed references. Check
signed widening, blocking overrides, clocked copies and invalid shapes.
Run the [array fixture and RV32B cores](../../synth-rs/benchmarks/r31/README.md#r50-fixed-unpacked-array-patterns)
through mapping and differential simulation. Check leading and trailing
zero counts and population count in both cores, plus carry-less
multiplication in Full.

#### R51 — Ibex multiplier, counters and debug triggers

**Goal.** Qualify the [single-cycle multiplier, hardware performance counters
and execution breakpoint](../../synth-rs/benchmarks/r31/README.md#r51-multiplier-counters-and-debug-triggers)
individually on the pinned core. Preserve shared AND definitions in
[local mux proofs](IR_SPEC.md#r42-partitioned-bit-to-aig-equivalence).

**Acceptance tests and evidence.** Run all three rows through the R46
stage proofs and differential replays with the existing SAT budgets.
Check adjacent operand and multiply-result writes and all four multiply
opcodes. Verify a counter carry, inhibition and high-word width. Program
an execution trigger from debug mode, resume and check the trigger cause,
saved PC and suppression of the target write. Prove the shared mux
example locally and detect swapped data inputs.

#### R52 — Ibex dummy instructions, SecureIbex and instruction cache

**Goal.** Extend the pinned sources at the same revision and qualify
[three more core configurations](../../synth-rs/benchmarks/r31/README.md#r52-dummy-instructions-secureibex-and-instruction-cache)
under the R40 startup reset contract.

**Acceptance tests and evidence.** Run each configuration through the R46
proofs and four export replays. Observe dummy instructions with no writes
to nonzero registers. Enable data-independent timing and check CSR readback
and alert outputs during normal execution. Supply synchronous tag and data
RAMs, check invalidation in both ways and require repeated hits on a loop
with known instruction words and register results.

#### R53 — Ibex register-file and instruction-cache ECC

**Goal.** Qualify [register-file and instruction-cache ECC](../../synth-rs/benchmarks/r31/README.md#r53-register-file-and-instruction-cache-ecc)
separately on the pinned RV32I core. Preserve complete codewords through
the external storage models and all four export replays.

**Acceptance tests and evidence.** Run both rows through the R46 proofs
under the R40 startup contract. Independently verify inverted SECDED
write codes and require quiet alerts in clean traces. Flip a register
check bit and require one major internal alert on that read. Exercise
a cache check-bit error in each bank on separate seeds. Require one
minor alert, invalidation of the affected way, refill, subsequent hits
and correct program completion.

#### R54 — Ibex memory-bus ECC

**Goal.** Qualify [memory-bus ECC](../../synth-rs/benchmarks/r31/README.md#r54-memory-bus-ecc)
with the pinned core's default 39-bit memory interface under `MemECC=1`.

**Acceptance tests and evidence.** Run the R46 stage proofs and replay all
474 output bits on four exports. Verify store codewords and clean responses
with fixed and variable bus delays. Flip a check bit separately on a fetch,
a load and a store acknowledgement. Require one major bus alert per fault,
the instruction access exception or internal NMI as appropriate, and the
expected CSR cause and address. Reject writes to the destination of a
faulting instruction fetch or load.

#### R55 — SecureIbex with combined ECC

**Goal.** Qualify [SecureIbex with all three ECC interfaces](../../synth-rs/benchmarks/r31/README.md#r55-secureibex-with-combined-ecc)
on the pinned RV32I core under the R40 startup reset contract.

**Acceptance tests and evidence.** Run the R46 proofs and replay all
508 output bits on four exports. Check every enabled interface on clean
and fault traces. Verify that data-independent timing stays enabled when
the cache turns on. Inject one fault per trace into the register file,
each cache bank and each of the three memory response paths. Require
the expected alert on the affected cycle and reject all extra alerts.
Retain the R53 cache recovery and R54 trap checks.

#### R56 — Secure pipeline with PMP, dummy instructions and prediction

**Goal.** Combine R55 with physical memory protection, dummy instruction
insertion, branch prediction and the writeback stage on the
[pinned core](../../synth-rs/benchmarks/r31/README.md#r56-secure-pipeline).

**Acceptance tests and evidence.** Run the R46 proofs and ten 768-cycle
traces on four exports. Check the dummy marker across writeback stalls,
branch recovery at loop exit, a denied PMP load and all six R55 fault
scenarios. Keep the security controls enabled across CSR changes.
Reproduce the upstream PC mismatch on a predicted direct jump separately
from the clean and fault traces. This alert remains a production blocker.

#### R57 — Secure pipeline with a branch-target ALU

**Goal.** Qualify the [secure-target configuration](../../synth-rs/benchmarks/r31/README.md#r57-secure-pipeline-with-a-branch-target-alu)
with prediction disabled and a dedicated branch-target ALU. Keep the
remaining R56 parameters and the R40 startup contract.

**Acceptance tests and evidence.** Run the R46 proofs and replay nine
768-cycle traces across four exports. Require 11 executions of the original
direct jump from `0xb8` to `0x90` without a PC alert on the clean trace.
Check seven backward targets and the final fall-through during each
countdown. Retain dummy writeback checks, PMP denial and all six R55
fault scenarios. Rerun R56 to confirm its predicted-jump regression.

#### R58 — Ibex top-level integration

**Goal.** Extend the [pinned Ibex checks](../../synth-rs/benchmarks/r31/README.md#r58-ibex_top-with-clock-gate-and-ram-models)
to the default and cache-enabled `ibex_top`. Map the core and integrated
flip-flop register file together. Keep the upstream clock gate and
single-port RAMs at explicit boundaries.

**Acceptance tests and evidence.** Require the R40 startup contract,
the R46 proofs and both equivalence rechecks on the logic partition.
Attach the upstream models to each of the four exports and compare all
464 output bits against the unmodified top on three 768-cycle traces per
configuration. Check both register read ports, clock stop, test override,
timer wakeup, debug entry and cache invalidation and hits. Pin the direct
synthesis diagnostic for the latch-based clock gate. Report the scope of
the partition proofs separately from the assembled simulation results.

#### R59 — Explicit latch inference and integrated clock gating

**Goal.** Recognize guarded `always_latch` assignments in both Typed RTL
frontends. Infer the low-phase latch and AND gate used by the pinned
Ibex design. Preserve transparency, hold and test override behavior
through word, bit, AIG and mapped Verilog export.

**Acceptance tests and evidence.** [CLI tests](../../synth-rs/crates/cli/tests/pipeline.rs)
exercise both assignment forms, data changes during transparency and
enable changes during the high clock phase. Reject transparent feedback,
unrelated clock gates and accidental combinational latches. Require the
[R58 top-level checks](../../synth-rs/benchmarks/r31/README.md#r59-inferred-clock-gate)
with the clock gate inferred in both configurations. Synthesize the
unmodified default top directly. Keep the RAM boundary for the cache
row and pin its remaining direct-synthesis diagnostic. Distinguish
logic partition proofs from waveform tests of the complete assembly.

#### R60 — Native SRAM inference and direct cache synthesis

**Goal.** Infer [synchronous single-port banks](IR_SPEC.md#r60-single-port-sram-boundaries)
in shared Typed RTL lowering. Synthesize the unmodified pinned
`ibex_top` with `ICache=1`. Remove the benchmark's manual RAM extraction
and reconnect the inferred banks at every export stage.

**Acceptance tests and evidence.** Require two 256 × 22 tag banks and
two 256 × 64 data banks. Retain the R59 clock gate and startup checks.
[Both top configurations](../../synth-rs/benchmarks/r31/README.md#r60-direct-cache-synthesis)
must pass the logic proofs and three 768-cycle differential traces per
export. Use [independent per-bit checks](../../synth-rs/crates/cli/tests/fixtures/sram_tb.sv)
on both typed frontends for full and masked writes, addressing and
registered read hold. Reject mismatched indices and masks. Keep the
4,096-bit packed-register limit and M7 proof intact. Report inferred
storage separately from mapped logic.

#### R61 — Formal SRAM equivalence

**Goal.** Prove the [single-port transition contract](IR_SPEC.md#r61-sram-transition-equivalence)
for every inferred R60 bank. Retain the separate logic proofs and
simulation checks for the assembled top.

**Acceptance tests and evidence.** Require UNSAT for the next value of
an arbitrary stored bit and registered read bit under arbitrary inputs
and matching prior state. Include idle, read, masked and full writes,
address misses and read-output hold. Check the actual word boundary
connections. Detect faulty transition expressions and swapped signals.
Refuse publication on SAT or an incomplete proof. Require a bank-specific
proof report for each of the [four Ibex banks](../../synth-rs/benchmarks/r31/README.md#r61-sram-equivalence)
and no bank reports on the default top. Run the two-frontend RAM fixture
and both top-level replay suites.

#### R62 — Formal latch and integrated clock-gating equivalence

**Goal.** Prove [settled latch transitions](IR_SPEC.md#r62-settled-latch-and-clock-gate-equivalence)
for both polarities and preserve the rising and falling edges of each
recognized clock gate. Keep the logic partition and R61 SRAM proofs.

**Acceptance tests and evidence.** Check two arbitrary consecutive
samples with a common arbitrary prior state. Require UNSAT for both Q
values and, for a gate, both output levels and both edge events.
Check final pin connections and gated register clocks. Detect wrong
polarity, bypassed storage, crossed pins and changed edge sensitivity.
Require budget exhaustion to prevent export. Retain both frontend
waveform tests and [the two Ibex configurations](../../synth-rs/benchmarks/r31/README.md#r62-latch-and-clock-gate-equivalence)
with a separate latch and gate proof in each run. Document the limits
of settled two-state observations.

#### R63 — Technology-specific storage mapping

**Goal.** Bind inferred latches, integrated gates and single-port SRAMs
to [storage cells](IR_SPEC.md#r63-storage-cell-binding) alongside a logic
Liberty library. Preserve the R61 and R62 proofs.

**Acceptance tests and evidence.** Require exact polarity, geometry and
pin contracts. Reject incomplete and ambiguous libraries. Count each
integrated gate once and include storage in total area. Replay both
frontend fixtures with external models, including masked and full writes.
Qualify [both Ibex tops](../../synth-rs/benchmarks/r31/README.md#r63-storage-mapping)
with the mapped assemblies and retain reproducible file lists. Distinguish
illustrative costs from process characterization.

#### R64 — Open PDK mapping and macro verification

**Goal.** Map both pinned Ibex tops with a reproducible
[IHP SG13G2 target](../../synth-rs/benchmarks/r64/README.md). Preserve the
R61–R63 contracts across structural cell bindings.

**Acceptance tests and evidence.** Pin source Liberty and simulation
models. Exercise both frontend paths with register and SRAM checks.
Flatten the bindings, require every leaf to exist in the original PDK
and reconcile the area sum including padded macros. Compare the mapped
and flattened assemblies against upstream RTL over three programs per
configuration. Retain the logic, latch and SRAM proofs and document
zero-delay simulation and physical timing limits.

#### R65 — OpenSTA with generated clocks and SRAM timing

**Goal.** Establish a reproducible [SG13G2 timing baseline](../../synth-rs/benchmarks/r65/README.md)
from both R64 flattened exports. Keep the full Liberty tables separate
from the area projection and exercise generated-clock propagation.

**Acceptance tests and evidence.** Verify the register clock partition,
latch, SRAM clock pins and static masks. Report setup, hold, recovery,
removal, gate loading and per-bank input and clock-to-output paths.
Reject missing reports and unexplained unconstrained endpoints. Retain
violations and document the I/O assumptions and limits of extrapolated
pre-layout delays.

#### R66–R80 — Synthesis runtime, early timing analysis and ASIC readiness

[R66](../../synth-rs/benchmarks/r66/README.md) measures the verified
compile, records nested worker spans and ranks serial and parallel opportunities
on arithmetic controls and Ibex. [R67](../../synth-rs/benchmarks/r67/README.md)
compares word, bit and AIG rankings with distinct OpenSTA endpoints.
[R68](../../synth-rs/benchmarks/r68/README.md) bounds concurrent architecture
trials using a CPU limit and memory reservations. [R69](../../synth-rs/benchmarks/r69/README.md)
reuses exact AIG lift comparisons and optionally prepares them in parallel
while retaining ordered SAT calls and cumulative limits.
Follow the [execution plan](PLAN.md) one milestone at a time. Use the
[feature register](FEATURES.json) for current scope, remaining gaps,
acceptance criteria and completion evidence. These proposals give
measurement and bounded CPU work priority over speculative acceleration.
[R70](../../synth-rs/benchmarks/r70/README.md) uses the R67 warnings and
mapped loads to distribute one data net and the gated clock on each Ibex top.
Check buffer polarity and connectivity, replay both exports and compare all
R65 timing groups before accepting the repair.
[R71](../../synth-rs/benchmarks/r71/README.md) compares bounded parallel
timing trials against serial selection and full timing rebuilds, including
load changes on shared fanout and fixed register boundaries.
[R72](../../synth-rs/benchmarks/r72/README.md) compares CPU and GPU costs
for two-leaf cut evaluation. R73 is deferred until measurements justify
qualification.
[R74](../../synth-rs/benchmarks/r74/README.md) reuses initial cover choices
across unchanged builds. Check cold, warm and edited exports against clean
builds, inject stale entries and measure concurrent synthesis separately
under a shared memory budget.
[R75](../../synth-rs/benchmarks/r75/README.md) tracks 28 external configurations
from seven projects through both frontend paths. Preserve the historical
R26 matrix.
[R76](../../synth-rs/benchmarks/r76/README.md) lowers fixed array-element
drivers and bounded reads. Prove row identity against read-first storage,
reject conflicting writes and compare mapped and expanded waveforms.
[R77](../../synth-rs/benchmarks/r77/README.md) samples the RHS and all
dynamic packed destinations before stores. Both frontends meet the Yosys
assertions and match an explicit arithmetic control on delay and area.
[R78](../../synth-rs/benchmarks/r78/README.md) checks diagnostic syntax
and package references before admitting the AXI response and increment
probes. Test hidden writes, implicit calls and folded unknown values.
[R79](../../synth-rs/benchmarks/r79/README.md) compares early predictions
with pin-load, placement, clock-tree, global-route and extracted timing.
Recheck connectivity, endpoint rank error, electrical violations and
reset and SRAM arcs across both corners and modes. Carry the open
physical checks into the R80 release assessment.

[R80](../../synth-rs/benchmarks/r80/scorecard.md) distinguishes regression
success from synthesis qualification. Compare both frontend profiles,
match parallel exports against serial proofs and separate current pin-load
timing from earlier routed measurements. Reproduce the [offline checks](../../synth-rs/benchmarks/r80/README.md).

#### R81–R83 — Physical repair, early path ranking and proof coverage

[R81](../../synth-rs/benchmarks/r81/README.md) rebuilds the physical
baseline from R80, groups loads by placement and checks every new branch.
Use the [paired results](../../synth-rs/benchmarks/r81/table.md) to explain
how speeding up reset release can improve recovery and violate removal.
Keep the unmodified input available whenever a timing or routing check
regresses.

[R82](../../synth-rs/benchmarks/r82/README.md) freezes peak-load weights
before comparing Ibex with an unrelated PULP FIFO. Use the [rank errors
and tie counts](../../synth-rs/benchmarks/r82/table.md) to distinguish
missing endpoint identities from poor predictions. Keep the model advisory.
[R83](../../synth-rs/benchmarks/r83/README.md) traces ordering comparisons
that drive mux selectors. Compare the [SAT work](../../synth-rs/benchmarks/r83/table.md)
before and after partitioning. Reproduce the OpenTitan tree proof, the
one-literal exhaustion and the failing validity-gate mutation.

## 6. Rust architecture and crate responsibilities

Only the workspace location (`synth-rs/Cargo.toml`), crate names, and binary
name are canonical. The physical layout below uses `crates/<name>` as a
conventional member directory; if the workspace manifest uses another member
path, follow the manifest. [ASSUMPTION: conventional member directories are
shown for readability; the manifest is authoritative.]

```text
synth-rs/
├── Cargo.toml                 workspace manifest
├── crates/
│   ├── sv-frontend/           lexer, parser, AST, spans, parse diagnostics
│   ├── ir/                    word/bit/AIG/mapped IR types + validators
│   ├── elaborate/             AST -> word-level netlist
│   ├── passes/                const_prop, dce, hashing, aig, sweep, techmap, equiv
│   ├── techlib/               Liberty subset parser + cell/timing models
│   ├── emit/                  Verilog, JSON, BLIF writers
│   └── cli/                   binary `synth-rs`, script verb dispatch, session state
├── scripts/
│   └── diff_test.sh           differential + simulation harness
├── examples/
│   ├── and_gate.sv
│   └── tb_and_gate.sv         self-checking testbench (name recorded in repo)
└── build/                     generated logs, netlists, waves (gitignored)
```

| Crate | Owns | May depend on | Must not do |
| --- | --- | --- | --- |
| `sv-frontend` | Tokens, AST, spans, syntax/subset diagnostics | Nothing in the synthesis stack | Resolve widths, elaborate hierarchy, optimize, or read Liberty |
| `ir` | Layer data types (word, bit, AIG, mapped), IDs, spans, validation rules, error types | Standard library / serde as needed | Parse text, perform file I/O, optimize, or depend on `sv-frontend` |
| `elaborate` | Native type analysis and specialization, R5 Typed RTL production, direct word lowering | `sv-frontend`, `rtl-ir`, `ir`, `passes` for reset proofs | Run Boolean optimization or map cells |
| `passes` | Pure IR transformations: `const_prop`, `dce`, `hashing`, `aig`, `sweep`, `techmap`, `equiv` | `ir`, `techlib` (mapping only) | Emit files, hold global mutable state, or skip equivalence checks |
| `techlib` | Liberty subset parsing, validated cell Boolean/sequential/timing models | `ir` types if shared; otherwise standalone models | Invent missing functions, zero-fill unsupported timing silently |
| `emit` | Deterministic Verilog, JSON, and BLIF serialization | `ir`, `techlib` models for rendering | Transform the design or hide unsupported constructs |
| `cli` | Argument parsing, script interpreter, session orchestration, exit codes | All crates above | Implement synthesis algorithms inside the CLI layer |

Dependency flow should stay acyclic: `cli` is the composition root;
`sv-frontend` and `ir` are lower layers; `elaborate` combines front end and IR;
`passes` transforms IR; `emit` only serializes. Keep validation in `ir` (or a
validator module shared by passes) so every stage can assert the same
invariants rather than redefining them.

The [R track](#typed-rtl-implementation-track) adds the four crates below.
The native producer stays in `elaborate`. Both producers build
`rtl-ir` designs. The caller passes validated designs to `rtl-lower`.

| R track crate | Responsibility | Boundary |
| --- | --- | --- |
| `rtl-ir` | Owned typed records, builder, validator and dump | Safe Rust, independent of both frontends |
| `rtl-lower` | Shared inference and flattening to `ir::WordNetlist` | Consumes validated Typed RTL, no parser or FFI dependency |
| `slang-sys` | Optional native build, C ABI and bindings | Contains unsafe interoperability code |
| `slang-frontend` | Safe import of elaborated slang designs | Uses `slang-sys` and `rtl-ir`, owns no synthesis passes |

### 6.1 Cross-cutting conventions

- **Diagnostics:** structured error code, message, optional span, and layer.
  CLI renders them consistently and returns nonzero on failure.
- **Validation:** each layer has a validator; passes validate input and output
  in tests and debug builds. A pass never emits a netlist that fails its layer
  invariants.
- **Determinism:** identical input and options should produce identical output
  ordering, names, and JSON where practical. Hash-map iteration order must not
  leak into emission. Determinism is a debugging property, not a substitute for
  correctness.
- **No hidden I/O:** passes and IR validators are pure; only `cli`/front ends
  read files and `emit` writes artifacts.
- **Evidence:** logs, netlists, VCDs, and coverage live under `build/`; generated
  evidence is never committed as proof of a run that was not executed.

### 6.2 What each pass must expose

Every pass in `passes` should have a small, reviewable interface: typed input,
options, typed output, and a stats record (cells before/after, nodes, depth,
area estimate, proof result). A functional pass is not complete until it can be
run through the SAT equivalence gate on a valid IR input, and a mapping pass is
not complete until the mapped result is validated and equivalence-checked
against its input using library models.

---

## 7. Briefing an AI for a milestone or task

The AI briefs inside section 5 are starting points. A real implementation brief
should fill every field below; ambiguity should produce questions, not silent
choices.

| Brief field | What to specify |
| --- | --- |
| Stage and milestone | M0..M9, which layer transition or pass, and the exact acceptance target |
| Crate and file ownership | Which crate(s) may change; which files are read-only; where tests and evidence belong |
| Input subset and schema | Exact SystemVerilog, Liberty, or SDC subset; IR clauses from `IR_SPEC.md`; unsupported constructs |
| Output invariants | Layer validator requirements, widths/signedness, clock/reset, state, determinism, spans/diagnostics |
| Semantics and edge cases | Reset/enable priority, signed comparison, overflow, collision behavior, unsupported behavior |
| Non-goals | What not to implement in this task (for example no tech mapping during M2) |
| Failure behavior | Hard-error conditions, nonzero exit, no partial outputs, `Unknown` never treated as passed |
| Acceptance and evidence | Exact commands, positive/negative tests, Icarus differential tests, SAT equivalence where available, artifacts |
| Reporting | Changed files, assumptions labeled `[ASSUMPTION]`, commands run, quoted results, remaining gaps |

Copy-pasteable template:

```text
You are implementing [milestone/task] in synth-rs at [path]. Read docs/synth-rs/
CURRICULUM.md and docs/synth-rs/IR_SPEC.md first. Scope: [stage, crate(s), files
you may edit]. Input: [SV/Liberty/SDC subset + IR section/clauses]. Output:
[IR layer/schema + invariants]. Preserve exactly: [width/signedness, clock/reset,
enable, state, hierarchy, determinism]. Non-goals: [explicit exclusions].
Failure behavior: [hard errors, diagnostics with spans, no partial output,
no silent fallback]. Acceptance: [unit tests, validator, Icarus differential
tests with self-checking tb, miter+SAT equivalence if the layer/passes exist,
negative tests] by running [commands]. Do not edit tests to weaken checks and
do not claim results you did not run. Report changed files, assumptions,
exact commands and results, and open questions. If the spec is silent or
conflicting, stop and ask before inventing behavior.
```

Red flags in a generated implementation or its report:

- widths or signedness "resolved later" in an IR that requires explicit widths;
- multi-driver, latch, undriven, or generated-clock issues silently fixed by
  tying to zero or picking a default;
- optimization passes without an equivalence check or with only simulation
  evidence once M4 exists;
- SAT `Unknown` or timeout reported as equivalent;
- sequential or FSM changes claimed proven without a stated reset and bound;
- Liberty fields missing and assumed zero;
- tests changed or skipped to get a green run.

---

## 8. Reading list

Read selectively alongside the milestones; you do not need every source before
starting M0.

| Source | Why it matters | Best milestone |
| --- | --- | --- |
| Yosys manual and `help` pages; YosysHQ/yosys source (`kernel/`, `passes/`, `techlibs/`) | RTLIL, pass manager, `stat`, `equiv_*`, `miter`, techmap, and how an open synthesizer is organized | Before M0, revisit at M5-M6 |
| ABC (Berkeley-ABC/abc) source and documentation | AIGs, structural hashing, rewriting, balancing, SAT sweeping, cut-based mapping, `cec` | M3-M6, M9 |
| Brayton and Mishchenko, "ABC: An Academic Industrial-Strength Verification Tool" (CAV 2010) | Compact description of the ABC algorithms and architecture | M4-M6 |
| Mishchenko et al., "Techmap" / "Cut-based technology mapping" and AIG rewriting papers | Practical rewriting and mapping algorithms | M5-M6 |
| G. De Micheli, *Synthesis and Optimization of Digital Circuits* | Classic synthesis foundations: Boolean optimization, two-level/multi-level logic, technology mapping | M1-M6 |
| G. Hachtel and F. Somenzi, *Logic Synthesis and Verification Algorithms* | Formal foundations, BDD/SAT, equivalence, sequential synthesis | M4-M7 |
| IEEE 1800 SystemVerilog LRM (2017 or 2023) | The actual source for width, signedness, expression, and procedural semantics; use as reference, not a target | M1-M2 |
| CIRCT documentation and MLIR talks/papers | Dialect layering, progressive lowering, hardware compiler infrastructure | M1-M3 |
| slang, Surelog/UHDM documentation and source | Practical SystemVerilog parsing, elaboration, diagnostics, and IR design | M1-M2 |
| Mockturtle (lsils/mockturtle) and EPFL benchmarks (lsils/benchmarks) | AIG/mapped logic library and reproducible benchmark circuits | M5-M6 |
| egg (egraphs-good) and egglog papers/docs | E-graph rewriting and extraction; research extension beyond the baseline pass set | After M5 |
| OpenROAD-flow-scripts (ORFS) and OpenROAD documentation | How synthesis hands off to physical design, SDC, and STA; flow reproducibility | M8-M9 |
| OpenLane documentation | End-to-end open flow configuration and evidence packaging | M9 |
| OpenSTA documentation/timing model | Delay calculation, timing graphs, constraints, and reporting | M8 |
| SymbiYosys / SBY documentation and ABC `cec` / Yosys equivalence docs | Formal evidence and external LEC handoff | M4, M7, M9 |
| SkyWater SKY130 PDK docs; GF180MCU PDK docs; IHP SG13G2 Open PDK; ASAP7 | Liberty cell views, standard-cell naming, and realistic library structure | M6-M8 |
| A. Kuehlmann et al. on SAT sweeping / bounded model checking; standard CDCL references | Candidate equivalence, proofs, and counterexample extraction | M4, M7 |

Practical reading order: Yosys manual + ABC overview before M2; De Micheli
chapters on logic optimization and mapping before M3-M6; IEEE 1800 width and
procedural rules before M2; PDK Liberty files and OpenSTA before M6-M8; CIRCT,
slang, egg, and open-flow docs as research enrichment.

---

## 9. Non-goals and explicit limits

The teaching synthesizer is deliberately bounded. It must not pretend to be a
production signoff flow.

- **Current language scope.** [R0–R11](TypedRTL.md) define the tested subset.
  The [planned roadmap](#systemverilog-synthesis-roadmap) expands it to
  include static interfaces, preprocessing and reusable RTL. Classes,
  virtual interfaces, dynamic testbench objects and runtime real or string
  operations remain outside the target. Diagnose unsupported constructs.
- **No behavioral testbench synthesis.** Testbenches, delays, file I/O,
  `initial` test scaffolding, and verification constructs stay in `tb/`.
- **No latches, tri-states, external bidirectional pads or implicit tie-offs.**
  R27 resolves supported internal buses before publication. Reject incomplete
  combinational logic, unresolved drivers and undriven nets.
- **No inferred, gated, divided, or generated clocks.** Clocks and resets must
  match the explicit policy; CDC synchronization and clock-domain checks are not
  implemented.
- **Two-state synthesizable values only.** `X`/`Z` are not optimized as don't-
  cares or silently converted to zero; `casex`/`casez` and similar constructs
  are outside the subset unless explicitly scoped with exact semantics.
- **No unbounded sequential equivalence claim.** Sequential checks are bounded
  or inductive under stated reset/assumption/depth; result scope must be
  reported.
- **No vendor RAM/ROM macro inference.** Memory lowering is limited to the
  documented small standard-cell subset.
- **No physical design or signoff.** No placement, routing, parasitic
  extraction, IR/EM, DRC/LVS, DFT/scan insertion, low-power intent, or foundry
  signoff. Timing reports are pre-layout estimates limited by the delay model.
- **No full Liberty or SDC.** Only the documented subset is parsed; unsupported
  fields/commands are rejected rather than guessed.
- **No production-quality QoR or runtime guarantees.** The tool optimizes for
  clarity, invariants, and proof obligations, not commercial benchmarks.
- **No trust in tests alone.** A claim of equivalence without a stated model
  and proof, or a timing claim without stated constraints and delay model, is
  not evidence.

---

## 10. Assumptions recorded for this curriculum

- [ASSUMPTION] Crate member directories shown as `synth-rs/crates/<name>` are
  conventional; the workspace `Cargo.toml` is authoritative.
- [ASSUMPTION] The M0 script language is a simple semicolon-separated verb
  stream with whitespace-separated arguments; richer quoting/options arrive
  with explicit later milestone briefs.
- [ASSUMPTION] Future CLI verbs and flags for equivalence, timing, or
  technology mapping are not canonical in M0; each must be defined by the
  milestone brief and `IR_SPEC.md` revision, while M0 verb meanings remain
  stable.
- [ASSUMPTION] The exact Liberty, SDC, memory, and sequential subsets are fixed
  incrementally at their owning milestones (M6-M8), with the baseline rules in
  `IR_SPEC.md` preventing silent extension.
- [ASSUMPTION] A single in-repo SAT engine and mapping support live in `passes`
  unless a later explicit architecture decision adds a crate; the seven-crate
  list is the baseline scaffold.


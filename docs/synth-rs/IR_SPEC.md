# `synth-rs` Intermediate Representation Specification

| Field | Value |
| --- | --- |
| Document status | Draft, includes native Typed RTL and M14 reset qualification |
| Document version | `0.3.0-draft` |
| Serialized envelope version | `ir_version: "0.3"` |
| Companion curriculum | [`CURRICULUM.md`](CURRICULUM.md) |
| Scope | IR layers, invariants, lowering and pass contracts for the educational `synth-rs` synthesizer |

Normative keywords **MUST**, **MUST NOT**, **SHOULD**, **MAY** are used as in
common standards practice. Anything marked **[ASSUMPTION]** is an inferred design
choice in this draft, not a requirement supplied from outside; see section 10.

---

## 1. Purpose, status, and conventions

### 1.1 Purpose

This document defines the intermediate representations and transformation
contracts for `synth-rs`, a from-scratch educational RTL-to-standard-cell
synthesizer in Rust. It exists so that an implementer or an AI agent can build
one stage without inventing hidden semantics, and so that every stage can be
checked against the same invariants and equivalence obligations.

The layers are:

1. **AST** - syntax with source spans; no hardware semantics.
2. **Word-level netlist** - flat multi-bit netlist with explicit widths,
   signedness, combinational cells, and explicit `dff` cells.
3. **Bit-level netlist** - 1-bit wires and primitive gates/muxes/DFF.
4. **AIG** - combinational and-inverter graph with complemented edges.
5. **Mapped netlist** - instances of library standard cells with pins, area,
   and timing annotations.

The [Typed RTL IR](#33-typed-rtl-ir) sits between layers 1 and 2.
It lets the native Rust frontend and a slang importer share hardware inference.
Sections 3.3–3.9 specify that path. Existing layer numbers remain unchanged.

The canonical tool conventions are: workspace `synth-rs/`, crates `sv-frontend`,
`ir`, `elaborate`, `passes`, `techlib`, `emit`, `cli`; binary `synth-rs`; M0
script mode `synth-rs -p "read_verilog a.sv; synth; write_verilog out.sv"` with
verbs `read_verilog`, `synth`, `stat`, `write_verilog`; harness
`synth-rs/scripts/diff_test.sh`; example `synth-rs/examples/and_gate.sv` plus
testbench.

### 1.2 Status

This draft includes contracts through M8.10 and the M9 handoff evidence.
Section 9.12 records M14 reset qualification. [R1 storage](../../synth-rs/crates/rtl-ir/README.md)
implements the data and location checks in sections 3.4–3.5.
[R2](../../synth-rs/crates/rtl-ir/README.md#r2-expressions-and-assignment-targets)
adds checked expressions and assignment targets.
[R3](../../synth-rs/crates/rtl-ir/README.md#r3-hierarchy-and-processes)
adds specialized instances, bindings, ordered statements and processes.
[R4](../../synth-rs/crates/rtl-ir/README.md#r4-validation-and-diagnostic-dumps)
adds whole-design validation and immutable publication.
[R5](../../synth-rs/crates/elaborate/README.md#r5-native-typed-rtl-producer)
produces Typed RTL from the native AST alongside direct elaboration.
[R6–R7](../../synth-rs/crates/rtl-lower/README.md) implement shared lowering.
[R8–R11](TypedRTL.md) cover native migration, optional slang import,
cross-frontend comparison and explicit sign casts.
The M0 status in section 9 is historical. Use the [handoff guide](RESUME.md)
and [M7 evidence](M7.md) for tested capabilities and commands.

### 1.3 Versioning and extension rules

- Every serialized IR document MUST contain `"ir_version": "0.3"`. Readers MUST
  reject a missing version or a version whose major/minor they do not implement.
- While the major version is `0`, a breaking schema change bumps the minor
  version (`0.1` to `0.2`); editorial or backwards-compatible clarifications
  bump `0.1.0` to `0.1.1`. Once `1.0` exists, normal semantic versioning applies.
- Adding a new cell opcode or a required field is a breaking change and MUST
  bump `ir_version`. Unknown cell kinds, opcodes, enum values, and unknown
  envelope fields MUST be rejected, never ignored.
- Extension data, when later approved, MUST live under an explicitly named
  optional field and MUST NOT alter the meaning of existing fields.
- A code change that extends a layer MUST update this specification and add
  acceptance tests in the same change. Silent extension by an implementation is
  a contract violation.
- IDs are scoped to one document instance. Across passes, preserved object IDs
  SHOULD remain stable for debugging, but a pass MAY renumber provided it
  updates all references and reports the mapping; semantic identity is carried
  by structure, not by numeric ID.

### 1.4 Briefing an AI against this specification

Every implementation brief MUST include the following:

1. **Milestone and ownership.** State M0..M9, the exact layer transition or
   pass, the allowed crates/files, and the files that are read-only.
2. **Specification anchors.** Cite this document by section and clause (for
   example "section 4, word cell typing") plus any subset document for
   SystemVerilog, Liberty, or SDC.
3. **Input and output schema.** State which layer is input and output, which
   opcodes/constructs are in scope, and which are explicitly unsupported.
4. **Non-goals.** Forbid later-milestone work (for example no Boolean
   optimization while elaborating at M2).
5. **Invariants and failure behavior.** List validator rules, required error
   codes, span requirements, and the rule that unsupported input is a hard
   error with no fallback or partial output.
6. **Evidence.** Require unit tests, layer validation, negative tests, Icarus
   differential simulation, and miter+SAT equivalence once M4 exists. Require
   the exact commands and quoted results in the report.
7. **Ambiguity rule.** Instruct the agent to stop and ask when this document or
   the product spec is silent or conflicting; never invent behavior. Inferred
   choices in a design proposal must be labeled `[ASSUMPTION]`.

An implementation brief MUST NOT ask an agent to relax an invariant to make a
test pass. If the specification itself is wrong, change it explicitly with
review and tests, then regenerate or repair the affected stage.

### 1.5 Error model

All stages report structured errors with:

```text
Error {
  code: string,          // stable diagnostic code, e.g. "E_LATCH"
  message: string,       // human-readable, includes expected/observed facts
  layer: string,         // "frontend" | "elaborate" | "rtl" | "word" | "bit" | "aig" | "mapped" | "techlib" | "sdc" | "sta" | "cli"
  span: SourceSpan?,     // required when the cause has a source location
  notes: [string]?       // optional secondary facts, related spans
}
```

Baseline codes: `E_SYNTAX`, `E_UNSUPPORTED`, `E_PARAM`, `E_HIER`, `E_WIDTH`,
`E_SIGN`, `E_UNDRIVEN`, `E_MULTIDRIVER`, `E_LATCH`, `E_LOOP`, `E_CLOCK`,
`E_RESET`, `E_STATE`, `E_BIT`, `E_AIG`, `E_MAP`, `E_LIB`, `E_SDC`, `E_TIMING`, `E_LIMIT`,
`E_EQUIV`, `E_CLI`, `E_IO`, `E_INTERNAL`. New codes MAY be added; existing meanings
MUST NOT silently change. Errors never print a partial "success" result.

---

## 2. Common concepts across layers

These definitions apply to every IR layer unless a layer narrows them.

### 2.1 Identifiers, names, and source spans

- **IDs** are nonnegative JSON integers (Rust newtypes such as `SignalId(u32)`,
  `CellId(u32)`, `BitId(u32)`, `NodeId(u32)`). An ID MUST reference exactly one
  object in its namespace within a document and MUST NOT be reused after
  removal within that document.
- **Names** are human-readable display strings. Connectivity and validation MUST
  use IDs, never string equality. After elaboration, display names SHOULD be
  deterministic and collision-free, but no pass may depend on a particular
  mangling suffix for correctness.
- **SourceSpan** is an optional-or-required field depending on the layer:

```text
SourceSpan {
  file: string,       // path as given to the front end
  start: u64,         // inclusive byte offset from file start
  end: u64,           // exclusive byte offset; end >= start
  line: u32,          // 1-based line of start
  column: u32         // 1-based byte column of start
}
```

  Byte offsets are authoritative; line/column are for diagnostics. Spans MAY be
  omitted on generated cells, but if present MUST be accurate. A lowering or
  pass SHOULD propagate a source span or an `origin` span to generated objects
  so diagnostics can point back to source. **[ASSUMPTION]** byte columns are
  used for the ASCII-oriented subset; a future Unicode-aware front end may add
  scalar columns while keeping byte offsets.

### 2.2 Width, signedness, and constants

- Every value-carrying signal, cell result, and constant has an explicit
  **width** `W >= 1` (JSON integer). Width `0`, negative width, or an
  unsized/unknown width is invalid in the word, bit, AIG, and mapped layers.
  The implementation MAY impose a maximum width; exceeding it MUST produce
  `E_LIMIT`, never truncation.
- **Signedness** is an explicit boolean `signed` on word-level signals/ports and
  on cell operands where specified. It is metadata used by signed comparison,
  arithmetic right shift, and sign extension. There are no implicit width,
  sign, or type conversions in the IR: the front end/elaborator MUST insert
  explicit `extend`, `slice`, or `copy` cells so each cell's operand widths
  match its typing rule.
- Every value has a two-state bit vector of exactly `width` bits. **`X` and `Z`
  are not representable** in the synthesis IR. A front end MUST reject
  literals, expressions, or constructs that require four-state or
  don't-care semantics unless a later explicit subset defines them.
- **Constant bit string:** JSON `"bits"` is a string of exactly `width`
  characters, each `'0'` or `'1'`, **most-significant bit first**. Bit index
  `0` is always the least-significant bit (LSB). Signedness does not change the
  stored two's-complement bits.
- Arithmetic is modulo `2^W` unless an operation is explicitly a comparison or
  shift. Overflow therefore wraps at the cell width; the elaborator chooses the
  width before the cell is created.
- **[ASSUMPTION]** Four-state/don't-care optimization is out of scope for this
  draft; rejecting `X`/`Z` is safer than choosing arbitrary two-state semantics.

### 2.3 Signals, drivers, loads, and bit identity

- A **signal** (word layer) is a named bus of `W` bits; a **bit-wire** (bit
  layer and below) is a single named bit. A **driver** is an input port (driven
  externally), a cell output pin connected to a net, or a constant cell output.
  A **load** is a cell input pin or an output port consuming a net.
- **Single-driver invariant:** each internal signal/bit and each output has
  exactly one driver; each input has no internal driver (it is driven by the
  environment). A driver that is an output port of a cell counts as its driver.
  Multiple drivers on any bit are `E_MULTIDRIVER`; missing drivers on a required
  internal net or output are `E_UNDRIVEN`.
- **No implicit tie-offs:** an undriven net is never silently tied to 0 or 1.
  Constants are explicit `const0`/`const1` bits or explicit constant cells.
  Unconnected cell inputs are invalid. Unused cell outputs MAY be omitted only
  if the cell type is defined as side-effect-free; otherwise output removal
  needs a pass-level equivalence justification.
- **Directed connections only in published IR.** R27 normalizes a subset
  of internal source-level inouts and wired nets before validation. No
  bidirectional, tri-state or strength-dependent hardware remains.

### 2.4 Clock, reset, and state policy

Every state element in the word and bit layers is an explicit `dff`. The
following policy applies to every `dff` and MUST be preserved by passes that
do not have a separate sequential-equivalence obligation:

- **One clock.** The clock operand is a 1-bit unsigned signal. It MUST resolve
  directly to a module input port and MUST NOT pass through combinational logic,
  division, gating, or another register. Both `posedge` and `negedge` are
  supported; the edge is explicit. A module MAY have more than one clock input
  in the IR, but the tool performs no CDC synchronization or crossing
  verification.
- **Reset.** A register has at most one reset with `reset_kind` in
  `{none, sync, async}`, `reset_active` in `{high, low}`, and a constant
  `reset_value` of exactly the register width (or one bit for a bit-level DFF),
  with bits only `0` or `1`. If `reset_kind == none`, no reset operand or value
  may be present. When reset is present, its operand is a 1-bit unsigned signal
  and its value is a constant bit vector.
- **Async reset source.** An asynchronous reset MUST be driven directly by a
  module input port (no combinational logic, no register) so that its
  assertion is not a derived glitch. **[ASSUMPTION]** this deliberately narrows
  supported async-reset structures; unsupported structures produce `E_RESET`.
  A synchronous reset MAY be driven by combinational logic, which is then part
  of the cone and equivalence obligations.
- **Enable.** At most one enable operand, active high, 1-bit unsigned. An
  active-low enable is represented by inverting the signal at the cell input.
- **Priority.** When reset is asserted, reset dominates clock, data, and enable.
  For an asynchronous reset, assertion takes effect independently of the clock;
  deassertion returns control to the next active clock edge. For a synchronous
  reset, at an active clock edge an asserted reset loads `reset_value`
  regardless of enable/data. When no reset is active at an active clock edge:
  if enable is present and low, `q` holds its value; if enable is present and
  high (or absent), `q` loads `d`.
- **Edge-only logic partitions.** R59 represents explicit transparent state
  and recognized clock gates outside the word through mapped partitions
  (§3.6). Reject inferred storage in combinational processes (`E_LATCH`)
  and arbitrary derived clocks (`E_CLOCK`). Power-up state is unspecified
  unless reset.
  Formal checks MUST state whether reset is assumed to have been applied.
- **One register per `dff` cell in the bit layer; one multi-bit register in the
  word layer.** A word `dff` has common clock/reset/enable for all its bits and
  lowers to per-bit DFFs with the same controls and per-bit reset values.

### 2.5 Cell naming and namespaces

Cell opcodes are lowercase strings and are layer-specific. A layer MUST reject
an opcode not defined for that layer.

| Layer | Allowed cell kinds / nodes |
| --- | --- |
| AST | Syntax nodes, not cells |
| Word | `const`, `unary`, `binary`, `compare`, `mux`, `slice`, `concat`, `extend`, `dff` |
| Bit | `const0`, `const1`, `buf`, `not`, `and2`, `or2`, `xor2`, `nand2`, `nor2`, `xnor2`, `mux2`, `dff` |
| AIG | Node 0 constant 0; primary-input nodes; 2-input AND nodes; inversion on edges |
| Mapped | Library cell names from the parsed Liberty subset; no unmapped primitives |

`mem_read` and `mem_write` are **reserved** names and
MUST NOT be accepted under `ir_version: "0.3"`. Division/remainder and other
undefined word opcodes are unsupported and MUST return `E_UNSUPPORTED` (or the
layer's unsupported-code error), never approximate logic.

### 2.6 Layer validation and document envelope

Each layer has a validator that checks structure, references, typing, driver
rules, cycle rules, and layer-specific invariants before and after transforms.
Validation failure is an error (`E_INTERNAL` only if caused by a tool bug;
otherwise the specific error code). A pass MUST NOT emit a document that fails
validation.

A serialized debug document has the common envelope:

```json
{
  "ir_version": "0.3",
  "kind": "word_netlist",
  "top": "example",
  "...": "layer-specific fields"
}
```

`kind` is one of `ast`, `word_netlist`, `bit_netlist`, `aig`, `mapped_netlist`.
Section 8 gives the JSON sketch and emission guidance.

---

## 3. Layer 1: AST (`sv-frontend`)

The AST records syntax and source locations for the approved SystemVerilog
subset. It does not carry resolved widths, signedness, hierarchy, or hardware
semantics. Every node has a `span` conforming to section 2.1; missing spans on
syntax-derived nodes are invalid.

### 3.1 Required node categories

| Node | Required fields | Notes |
| --- | --- | --- |
| `SourceFile` | `path`, `items`, `span` | Root holding modules and syntax-level declarations |
| `ModuleDecl` | `name`, `ports`, `params`, `items`, `span` | One module declaration; duplicate names are rejected during elaboration |
| `PortDecl` | `name`, `direction`, `type`, `span` | Direction is `input` or `output`; `inout` is unsupported and MUST be rejected |
| `ParamDecl` | `name`, `is_local`, `value_expr`, `span` | Parameter/localparam syntax; constant evaluation happens at elaboration |
| `NetDecl` | `name`, `net_kind`, `signed`, `width_expr?`, `span` | `net_kind` in `wire`, `reg`, `logic`; packed dimensions only |
| `ContinuousAssign` | `lhs`, `rhs`, `span` | Always active; no delays or strengths |
| `Always` | `kind`, `edge?`, `sensitivity`, `async_reset?`, `body`, `span` | `always_ff` has one clock edge and an optional asynchronous reset edge. `always_comb` has neither |
| `Stmt` | kind-specific fields, `span` | `Block`, `Assign` (blocking or nonblocking), `If`, `Case`, `Null` only if in the approved grammar |
| `CaseItem` | `patterns`, `body`, `span` | Only plain `case`; `casex`, `casez`, and wildcard matching are unsupported |
| `Instance` | `module_name`, `instance_name`, `connections`, `span` | Connections are ordered or named as supported by the grammar |
| `Generate` | `kind`, `condition` or range, `body`, `span` | Syntax only; unrolled during elaboration |
| `Expr` | kind-specific fields, `span` | `Literal`, `Ident`, `Unary`, `Binary`, `Ternary`, `Concat`, `SignCast`, `Select` (bit/part), possibly parentheses preserved or folded |

Literal expressions MUST retain enough lexical information to recover the
declared size (if any), base, signedness marker (`'s`), digits, and span.
The elaborator, not the parser, applies SystemVerilog literal sizing rules.

### 3.2 Parser obligations and rejection

- The parser MUST hard-error on any construct outside the approved grammar with
  `E_SYNTAX` or `E_UNSUPPORTED` and a span. It MUST NOT skip tokens, recover
  silently, or create an "unknown/opaque" AST node that later stages ignore.
- Unsupported examples include classes, interfaces, packages beyond any
  explicitly approved subset, aggregates and enums outside R15, dynamic
  arrays/queues/strings/reals, functions/tasks (unless explicitly approved),
  delays, event controls outside the clock/reset policy, `initial` blocks in
  synthesizable input, `fork`/`join`, `casex`/`casez`, `X`/`Z` literals, and
  assertions/testbench constructs.
- Syntax accepted by the parser is not necessarily semantically valid:
  latches, multiple drivers, width errors, and illegal clocks/resets are
  detected by elaboration with their own error codes.
- The AST is a tree, not a synthesis DAG. No equivalence property between ASTs
  is defined; preservation obligations are that the AST faithfully represents
  the parsed text and retains spans.

### 3.3 Typed RTL IR

**Status and scope.** This in-memory contract applies to producers
and consumers of Typed RTL. It adds no serialized kind, CLI command or word
opcode. The existing direct AST-to-word path remains the migration reference.
The first target is the synthesis subset in sections 2 and 4, including the
qualified startup path in section 9.12. Accepting additional syntax in slang
does not extend that subset.

```text
Native AST -> native type analysis and specialization --+
                                                       +-> Typed RTL -> shared lowering -> WordNetlist
slang elaborated design -> Rust importer ---------------+
```

A producer MUST select one top, bind names and ports, specialize instances,
evaluate parameters and bounds, expand generate constructs and resolve all
expression contexts. It MUST expand supported procedural loops in execution
order within the expansion budget or reject them. It MUST preserve every
selected driver, assignment, event and initializer. Unsupported behavior
MUST fail at its source span, even if the producer could omit its result.

The `rtl-ir` crate owns the resulting data in safe Rust. A design
MUST remain usable after dropping the parser, source buffers and slang
compilation. No frontend node, FFI handle, address, callback or unresolved
name may be needed to interpret it. The `rtl-lower` consumer owns
driver checks, process evaluation, register and memory inference, hierarchy
flattening and construction of a validated `ir::WordNetlist`. Neither producer
may preselect a hardware implementation for a process.

The R5 native API `elaborate::typed_rtl(ast, top, sources)` takes the
original path and text for each input. A caller MAY release all frontend
data before calling `finish()`. The resulting design retains the distinction
between legacy edge processes and `always_ff`. Structural validation alone
does not discharge the driver, memory or reset obligations in section 3.7.

The optional R9 API `slang_frontend::typed_rtl(path, source, top)` accepts
one buffer. R13 adds `slang_frontend::project(sources, top, options)` with
ordered (path, text) pairs and per-call options. Slang owns preprocessing.
The returned builder MUST retain byte spans in the corresponding source
file, including headers. Use the macro invocation for expanded locations.
For a range crossing buffers, retain a point at its start. Compiler and
adapter diagnostics MUST preserve available include and macro context.
The C++ compilation and adapter snapshot MUST be released before
the caller validates the Rust builder. See the [pinned build and supported
subset](../../synth-rs/crates/slang-sys/README.md).

The CLI accepts `synth -frontend direct|native|slang`. Selection applies
to that command only. The default `direct` path retains the M2 behavior
in section 9.4. The `native` and `slang` paths MUST validate Typed RTL
and apply the section 3.7 publication checks using the session SAT limits.
Both support `-top NAME` and the section 9.12 reset option. With no
explicit top the native path requires a single module and slang requires
a unique elaborated root. Slang requires a feature-enabled build.
An unavailable frontend MUST fail without fallback.

R13 takes sources in `read_verilog` order. Slang-only options on `synth`
are repeatable `-I DIR` and `-D NAME[=VALUE]`, one `-std 2017|2023` (default
2017) and one `-unit file|single` (default file). File mode isolates
preprocessor state between sources. Single mode shares it in order.
Predefines apply to each unit. Reject duplicate input paths, invalid
options and compilation failures before publishing hardware. Header
contents are resolved at synthesis time. Limit include depth to 64.

#### R14 package resolution and specialization

The slang producer resolves package qualifiers, explicit and wildcard
imports, type aliases, parameter values and types, array queries and
constant functions during elaboration. Only resolved hardware crosses
into Typed RTL. A typedef preserves packed ranges and signedness.
Generate loops and selected branches preserve scope names and indices
in instance paths. Inactive branches allocate no hardware. Use the span
of the specialized use for constants and bindings. Retain R9 hierarchy,
generate and record limits. Reject ambiguous or cyclic definitions,
unsupported hardware types and runtime calls in constant contexts.
R19 handles runtime calls in synthesizable expressions and statements.

A repeatable slang-only `-P NAME=INTEGER` overrides an integral top value
parameter for one synthesis command. The CLI accepts signed 32-bit decimal
values. Each name MUST be a distinct simple identifier. After elaboration
check the selected top for an overridable value parameter with that name
and verify the resolved value equals the requested integer. Reject unknown,
local, type and lossy overrides. Type parameter specialization uses source
syntax. No new serialized IR fields or cell operations are needed.

### 3.4 Design, identity and hierarchy

The following records specify logical fields. Storage layout is private.
R1 stores file metadata, spans, types and constants in append-only tables.
It MUST reject foreign IDs even when their numeric indices are in bounds
(`E_REF`). File length and line starts allow checked span creation after
source buffers are dropped. Invalid byte ranges produce `E_SPAN`.
`[T]` denotes an ordered list and `T?` an optional value. Each table has a
distinct design-local ID type per section 2.1. Each source-derived record
carries a `SpanId` into the design's span table, omitted below for brevity.
A generated conversion or expanded statement MUST retain its originating
span. Instance paths and generate indices disambiguate repeated expansions.

```text
Design     { top: InstanceId, instances, signals, types, exprs, lvalues,
             statements, processes, spans }
Instance   { name, module_name, parent: InstanceId?, children: [InstanceId],
             ports: [Port], signals: [SignalId], bindings: [Binding],
             continuous: [Continuous], processes: [ProcessId] }
Port       { name, direction: input | output, signal: SignalId }
Signal     { owner: InstanceId, name, kind: net | variable | temporary, ty: TypeId,
             initializer: ExprId? }
Binding    = Input(child_port: SignalId, source: ExprId)
           | Output(child_port: SignalId, target: LvalueId, conversions: [Step])
Continuous { target: LvalueId, value: ExprId }
```

- Instances form a finite rooted tree. Each child has one parent and its
  own specialized objects. Keep ports in declaration order. Generate scopes
  contribute distinct identities and deterministic path components.
- Every signal belongs to exactly one instance. A port references a local
  signal. Within a process or continuous assignment all reads and targets
  are local. A parent owns exactly one binding per direct child port.
  Top ports have no parent bindings. Only bindings cross instance boundaries.
- An input source is a parent expression converted to the child port's value
  type. An output flows from the child port through the ordered conversion
  steps into a parent target. The final type MUST match the target. An empty
  sequence denotes identity. Connections MUST preserve bit order. Inouts,
  unresolved modules and missing bindings fail in this profile.
- A net declaration assignment becomes a continuous driver. A variable
  initializer is a destination-typed constant associated with the declaration.
  Keep its bits and origin for reset qualification. It supplies neither a
  continuous driver nor an implicit reset.

At R3, the parent records each binding against the child port's signal ID.
Construction rejects duplicate connections, direction mismatches and
nonlocal references, including references inside array indices. Call
`Design::check_bindings` after adding all ports to check completeness.
Variable initializers and case patterns enter the IR as folded `Bits`
expressions. The declaration and initializer keep separate source spans.

### 3.5 Types, values and expressions

```text
Type       = Packed(width: u32, signed: bool, dimensions: [Range])
           | Array(element: TypeId, bounds: Range)
Range      { left: i64, right: i64 }
Expr       { ty: TypeId, kind: ExprKind }
ExprKind   = Bits(msb_first) | Read(SignalId) | Convert(Step, ExprId)
           | Unary(op, ExprId) | Binary(op, ExprId, ExprId)
           | Choose(test, when_true, when_false) | Concat([ExprId])
           | Slice(base, offset, width) | Select(base, index, layout)
           | Element(array: SignalId, index: ExprId)
Step       { op: zero_extend | sign_extend | truncate | reinterpret,
             result: TypeId }
```

Every expression produces a packed value. Width and signedness define its
arithmetic type. Packed dimensions describe indexing, outermost first.
When present their checked size product MUST equal the positive width.
An empty list denotes a scalar or normalized vector indexed from the LSB.
A range has size `abs(left - right) + 1`. The right bound is the least
significant packed element. A retained `Type::Array` has one unpacked dimension
with declared indices and packed element type. Access it only by element.
R16 normalizes fixed data arrays before constructing Typed RTL.

A producer MAY retain declared two-state or four-state provenance for
diagnostics. All values obey section 2.2. A declaration such as `logic` is
permitted under that contract. An observable X/Z data literal,
unknown-dependent operation or unproven out-of-range access MUST fail.
R29 may eliminate literal bits only after proving them unobservable.
R24 literal masks are comparison syntax and never become unknown IR data.
Bounds, products and offsets MUST use checked arithmetic. Reject an exceeded
implementation limit with `E_LIMIT`.

In R1, zero or inconsistent widths and unrepresentable range sizes or
packed dimension products give `E_WIDTH`. A valid packed width beyond
65,536 bits gives `E_LIMIT`, matching the native producer. A constant
references a packed type and a source span. Its bits MUST already have
the exact width and order in section 2.2.

Expression edges form a DAG. A read references a declaration, never its
driver expression. The result of a read depends on the current procedural
environment. Sharing an expression ID does not permit caching its value
across a blocking write.

| Form | Required semantics |
| --- | --- |
| `Bits`, `Read`, `Element` | Exact bits per section 2.2, declared packed value, or addressed element respectively. Preserve the resolved element width and sign. |
| `Convert` | Apply one explicit step. Extension strictly widens with zeros or the signed operand's sign bit. Truncation strictly narrows to low bits. Reinterpretation preserves width and bits. Use separate steps for changes of sign and width. |
| Unary and binary | Use section 4.2 unary, binary and compare semantics. Resolve operand widths and signs before the operation. Comparisons have identical operand value types. Shift counts retain their own width and are interpreted unsigned. |
| Truth and choice | Normalize truth to unsigned one-bit nonzero, e.g. `red_or`. Logical AND/OR combine truth bits. `Choose` selects the first arm for one and the second for zero. Both arms match the result value type. |
| `Concat`, `Slice` | Nonempty concatenation places the first member at the MSB. A slice takes a positive width starting at a normalized LSB offset. Both produce unsigned bits. |
| `Select` | Retain the index expression, declared range, element stride in bits, selected width and direction. For index i, element offset is `abs(i - right) * stride`. For a part select use the lesser endpoint offset. Prove the entire selection in bounds before lowering. |

The producer MUST account for assignment context before fixing operation
types. Self-determined operands such as concatenation members retain their
own widths. Resolve constant-only operations before import. No consumer
may infer an operation's sign from its destination or widen a wrapped result
to recover a carry. Conversion steps MUST compose in order, including on
port bindings. A sign extension takes and returns signed values. A zero
extension takes and returns unsigned values. Truncation preserves sign
metadata until any explicit reinterpretation.

#### R2 construction and selection rules

Insert operands before users. Reads, constants and array elements retain
their declared type IDs. At an arithmetic or bitwise operation, the operands
and result MUST match in width and signedness. A shift uses the data operand's
type and an independently sized unsigned count. A comparison is stored as
`Compare` with the section 4.2 comparison opcode. Logical operators combine
normalized truth bits. A conversion chain is checked in sequence. Lower a
signed truncation to an unsigned low slice followed by bit-preserving
reinterpretation back to signed in the word representation. Section 4.2
requires `copy` to preserve sign, so it cannot perform that reinterpretation.

For a dynamic packed select, `Layout { range, stride, width, direction }`
uses the outermost declared range (default `[W-1:0]`), stride in bits per
element and positive total width in whole elements. The second endpoint
is the index plus (`+:`) or minus (`-:`) `width / stride - 1`. Both
endpoints MUST be in range for every possible index. The result is unsigned.
The R2 implementation uses conservative intervals for indices up to 64 bits
and rejects unproven domains with `E_WIDTH`. The same bounds rule covers
unpacked element reads and writes.

#### R11 sign casts

`$signed(expr)` and `$unsigned(expr)` each take exactly one packed argument.
Resolve the argument at its self-determined width. Preserve all bits in
their original order. The result has the same width with signed or unsigned
interpretation respectively. A cast does not propagate the enclosing
assignment width into its operand. Fold a constant cast to exact bits.
Represent a runtime cast with the existing width-preserving `Reinterpret`
step. Apply any subsequent resizing separately. Lower sign changes using
a bit-preserving operation such as OR of a value with itself. A word copy
requires identical signedness.

A cast is a value expression. Reject a cast as an assignment target,
incorrect arity, a whole unpacked array argument or four-state data.
The existing conversion validator MUST reject width-changing
reinterpretations. No new word opcode is required.

#### R15 packed aggregates and integral casts

The optional slang producer resolves field names and enum literals before
publication. Export integral width, signedness and packed array bounds.
A packed struct puts the first member at the MSB. Slang supplies each
field's normalized offset from the LSB of its immediate parent. A packed
union aliases all members at offset zero with identical widths. Reject
tagged, soft, unequal-width and unpacked unions. Enum values use the
resolved base type and encoding. An explicit integral cast can produce
an unnamed encoding. Preserve those bits under the two-state policy.

Represent a member read by a checked `Slice`. Restore signed field types
with `Reinterpret` before extension. Static nested selections compose
offsets within each parent. For a packed array of aggregate elements,
include the element's bit width in the dimension product. Array indexing
retains the declared direction of each range. Apply the section 3.5
conversion steps for explicit integral casts, retaining the destination
layout even if only the bounds change.

For packed expression patterns, use the elaborated member sequence in
declaration order. Slang resolves positional entries, named entries and
defaults and checks duplicate keys and type compatibility. Each element
has its destination width before `Concat`. Restore the aggregate sign
after concatenation. No new serialized IR or word operation is required.

#### R16 fixed arrays and runtime selectors

Slang validates array assignment and port compatibility before the Rust
importer normalizes fixed data arrays. Record unpacked dimensions before
packed dimensions, outermost first. Flatten the storage as an unsigned
vector of at most 65,536 bits. Each array layer contributes
`abs(index - right) * element_width` to the LSB offset. A whole-array copy
maps corresponding positions in declaration order. Restore the declared
element signedness on the final read. Top-level ports expose this flat
layout. Preserve the M7 indexed nonblocking template for memory
recognition and proof. No implicit general RAM support follows from R16.

Runtime bit and constant-width indexed part accesses MUST prove both
endpoints in range. Use the conservative expression interval for up to
64 index bits. Within an if or ternary arm, the slang importer may intersect
that interval with dominating comparisons of the same immutable input to
a constant. True conjunctions contribute both facts. Value-preserving
extensions and same-sign reinterpretations keep the identity. Truncations,
signedness changes and mutable temporaries cannot carry these facts.
Reject unproved domains with `E_WIDTH`.

Use `Select` for unconditional dynamic reads and checked static slices
with equality muxes for guard-dependent reads. Expand each procedural
runtime write into a case per indexed dimension with static slice targets.
Evaluate selectors before updating any destination. Each selected arm
uses the original RHS and the assignment kind from section 3.6. Later
writes win on overlapping bits. Limit indexed expansion to 16,384 units
per import, counting selector alternatives and nested case expansion.
Reject excess work with `E_LIMIT`. Variable-width selects and dynamic
array allocation remain unsupported. The serialized IR is unchanged.

#### R77 simultaneous packed destinations

For a procedural concatenation, flatten nested members in source order.
Use the assignment-sized RHS, including any extension or truncation, once.
Before any destination store, assign it and every runtime selector to
blocking temporaries. Split the RHS from the most significant end and
reinterpret each portion at its destination type. Preserve the original
blocking or nonblocking kind on each store. Ordinary disjoint static
concatenations retain their original representation.

A runtime member selects a bit or fixed-width part of a static packed
base. Require an unconditional in-range interval for each member. Multiply
interval endpoints with checked arithmetic and fall back to the full
result domain on overflow or width wrap. For descending zero-based
vectors of whole words, reduce unsigned `i*K +: K` and
`i*K+(K-1) -: K` to a word selector only when the arithmetic cannot
truncate. Emit independent static-slice cases, charging the R16 budget
by the sum of choices. A proven exhaustive interval may use its last
arm as the default in the two-state model.

Reject intersecting possible destination ranges with `E_MULTIDRIVER`.
The [R77 Yosys profile](../../synth-rs/benchmarks/r77/README.md) permits
repeated whole one-bit signals within one assignment in source order.
The rightmost write wins. This exception excludes repeated slices,
indexed aliases and conflicts across processes. Coverage, state startup
and driver checks still apply. The temporary destination list is builder
state only. No new serialized node is required.

#### R17 packed operators

Slang resolves conversions, signedness and expression widths before import.
Retain those intermediate widths, including the self-determined shift
count and exponent. Arithmetic wraps at the resolved result width W.
Overshifts fill with zero except for signed arithmetic right shifts,
which copy the sign bit. In the checked two-state domain, case equality
and inequality use ordinary equality and inequality. Unknown constants
remain unsupported. Slang may fold constant expressions before expansion.

For fixed packed stream operands, concatenate in source order. A rightward
stream preserves the bits. A leftward stream takes successive slices from
the least significant end, preserving order inside each slice. Append any
partial high slice last. Align the result to the destination MSB and pad
low bits with zeros. Reject narrowing stream assignments and stream
`with` clauses. Stream width is limited to 1 through 65,536 bits.

For runtime `/`, `%` and `**`, require W at most 32. Prove the divisor
nonzero by interval or a dominating nonzero test on the same immutable
input under the R16 identity rules. Discard branch facts on exit.
Otherwise report `E_UNSUPPORTED`. Divide unsigned magnitudes by comparing
and subtracting each successive dividend prefix. Restore the quotient
sign for truncation toward zero and the dividend sign for remainder.
Minimum signed divided by minus one wraps to minimum with zero remainder.

Power requires a proven exponent range within 0 through 255. Start with
one, including for zero to the zero power. Square the base and multiply
for selected exponent bits, retaining W bits at every step. Reject possible
negative exponents with `E_UNSUPPORTED`. Use `E_LIMIT` for excess width,
exponent magnitude or expansion cost. Charge the shared R16 budget one
unit per reordered stream slice, W² per divide or remainder and W² times
the bit length of the maximum exponent per power. All expansions use
existing Typed RTL expressions and preserve the serialized format.

### 3.6 Targets, processes and execution order

```text
Lvalue     { ty: TypeId, kind: Target }
Target     = Signal(SignalId) | Slice(LvalueId, offset, width)
           | Concat([LvalueId]) | Element(array: SignalId, index: ExprId)
Process    { owner: InstanceId, kind: always_comb | wildcard | always_ff | edge_always | always_latch,
             events: [Event], body: StmtId }
Event      { edge: rising | falling, signal: SignalId }
Stmt       = Empty | Block([StmtId]) | Call(body: StmtId) | Return
           | Assign(blocking | nonblocking, LvalueId, ExprId)
           | If(test: ExprId, then: StmtId, otherwise: StmtId?)
           | Case(selector: ExprId, arms: [Arm], default: StmtId?)
Arm        { patterns: [ExprId], body: StmtId }
```

- Targets name writable storage. Apply the same bit layout as reads. A
  concatenated target consumes the RHS from MSB to LSB in member order.
  Check each write for legal ownership, overlap and supported granularity.
  R15 lowers static field targets to checked unsigned slices after sizing
  the RHS for the declared field. Split partial continuous drivers into
  bit lanes. Reject overlapping drivers. R47 permits disjoint continuous
  and combinational writers. A blocking field write replaces only its selected bits.
  Track assigned bits through each branch and intersect coverage at joins.
  Reject reads of unassigned bits and incomplete final assignments.
  For clocked fields, merge each write into the pending word, using old Q
  on paths without a pending update. All RHS reads still see pre-edge Q.
  Reset inference requires a complete constant per reset register.
- Assignment and continuous RHS values MUST match the target width and
  signedness after explicit conversion. Blocks execute in list order. If
  tests are truth bits. Plain case uses the first matching arm in source
  order, with constant patterns normalized to the selector type. Execute
  the default only if none match. Preserve absence of an else or default.
- Combinational processes have no explicit edges. A blocking assignment
  updates the current environment immediately. Branches start with the same
  incoming environment and merge their final values. Check read-before-write
  and path coverage per section 4.3. Wildcard forms require an external
  runtime read. Continuous drivers operate independently of statement order.
- R59 `always_latch` has no event list. Accept a single guarded
  whole packed variable assignment without an else. The enable MUST
  resolve to an unsigned scalar input with known polarity. Preserve
  blocking or nonblocking scheduling. A transparent latch follows D
  while enabled and holds Q otherwise. Reject transparent feedback and
  cascades, partial writes, first-edge startup contracts and combinations
  with the M7 memory wrapper. In slang import a private runtime initializer
  may be discarded only for a pure expression on an unreferenced symbol.
- Represent each latch in `Hardware.latches` by its control, polarity,
  scheduling, width, D output, Q input, optional gated clock input and
  source span. For a scalar low-transparent latch the continuous AND of
  Q and its control in either operand order may supply a clock through
  direct port bindings. Restore this gate and the latch together around
  each Verilog export. The logic partition MUST see Q and the gated clock
  as independent inputs and retain D as an observable output. Equivalence
  results and mapped area apply to that partition. Require the separate
  R62 transition proof and waveform checks for the shell. No physical
  latch or clock gate timing model is implied.
- Edge processes retain all events in source order. Evaluate guards, RHS
  values and write indices from the pre-edge environment. Schedule updates
  simultaneously. The last executed nonblocking write to a register wins.
  No write means hold. Reject blocking state writes. Infer the clock and
  asynchronous reset from event identity and the outer guard, independent
  of event order. Enforce sections 2.4 and 4.3 after tracing port bindings.
- Preserve array accesses until inference. For section 4.1 synchronous
  memory, a read concurrent with a write to the same address observes the
  old word. Reject unsupported port, index, reset or enable patterns.

R3 builds each statement tree bottom-up. A statement ID can belong to one
enclosing statement or one process. A failed attachment MUST leave the
children available for a corrected parent. An absent branch remains distinct
from an explicit `Empty`. The process retains the source order of edge
events until control inference.

#### R18 procedural control flow

The slang adapter expands fixed `foreach` dimensions in declared order,
constant integral `repeat` counts and single-index `for` loops with an
evaluable initializer, condition and step. Nonpositive repeat counts and
initially false loop tests produce empty blocks. The adapter caps expansion
at 16,384 steps including generate expansion and visited foreach indices.
Reject dynamic bounds with `E_UNSUPPORTED` and excess work with `E_LIMIT`.
A runtime exit cannot justify an otherwise unbounded loop.

Assign each packed block declaration a distinct `Temporary` identity per
expansion. An automatic initializer becomes an entry assignment. Reject
static initializers. Temporaries have no port, wire, reset or retained
state. Only blocking writes may target them. Reads use the current value
on both combinational and edge paths. A read without a definite assignment
is `E_LATCH`. Pending nonblocking writes never feed a register read on the
same edge.

For each loop containing jumps, start with a true running flag and set
the iteration flag on entry. A continue clears the iteration flag, gating
the remaining statements. A break clears both flags and disables subsequent
iterations. Use independent flags per nested loop. Lower all flags as
blocking temporaries and preserve the order of writes already executed.

Normalize exact two-state case labels to folded constants. This includes
exact labels under `casez` and `casex`. Reject X/Z literals and wildcard
masks outside the R24 exceptions. Expand simple inclusive `case inside` ranges with
constant endpoints matching the selector's signedness and width up to
64 bits. Charge one R16 expansion unit per value. Reject reversed ranges.
An unmatched case without a default preserves the incoming environment.
Apply ordinary definite assignment checks at each read and process output.

| Qualifier | Disjoint arms required | Coverage required |
|---|---|---|
| `unique` | yes | yes |
| `unique0` | yes | no |
| `priority` | no | yes |

Check case overlap between distinct arms after conversion. Prove coverage
with a default or all reachable two-state labels, undoing extensions so
unreachable values cannot fill gaps. For an if chain a final else supplies
coverage. Prove multi-arm disjointness and coverage without else using
distinct equality tests on one direct signal against sized constants.
Reject unproved obligations with `E_UNSUPPORTED`. Preserve first-match
semantics for every accepted decision. Qualifiers never create don't-care
values or override latch checks.

#### R19 automatic calls

Preserve slang's elaboration of constant calls. For runtime calls the
optional frontend expands automatic functions with packed results and
zero-time automatic tasks. Each invocation owns fresh packed temporaries
for arguments, locals and any result. Bind named arguments to formal
positions before expansion. Resolve actuals in the caller before entering
the callee. Charge one adapter expansion unit per call against the shared
16,384 limit. At most 32 callees may be active at once. The adapter's
nesting and record limits still apply. Reject runtime recursion, static
local state, timing controls, reference arguments and nonlocal writes.

1. Evaluate input and inout values in formal order and copy them into
   private slots with assignment conversions. Output slots start undefined.
   Nested input-only functions execute before the containing expression.
   Only calls without caller-visible writes may appear in larger expressions.
2. Represent the expanded body as `Call(body)`. Validate that its writes
   target blocking temporaries. A function can assign its result variable
   or supply an expression to `return`, which writes the result before
   `Return`. A bare task return leaves the current output values intact.
   Reject a return outside a call with `E_STATE`.
3. A return saves the current values and exits only the innermost call.
   Merge continuing paths separately so later statements cannot overwrite
   saved values. At the call boundary merge all returned and fall-through
   paths. Read the result and each output only after this merge. A missing
   definite assignment produces `E_LATCH`.
4. Copy output and inout values back with blocking assignment conversions
   in formal order. Require disjoint static packed destinations, including
   a writable function's result destination. A value input may alias a
   destination because its snapshot precedes all writes. A function with
   writable arguments must be the direct RHS of a blocking assignment.
   Write the result after argument copy-back. Clocked processes retain
   the R18 distinction between blocking temporaries and register updates.

A continuous RHS or input port expression with calls uses a combinational
process to compute its value before wiring the original destination.
Call boundaries disappear during word lowering. The serialized format
and cell set are unchanged.

#### R20 interfaces and modports

The slang path resolves static interface instances, including array elements,
before publishing Typed RTL. Identify each member by its elaborated instance
path. Connect direct input and output modport views through synthetic
directional ports at each intervening module boundary. Retain declaration
locations and match widths, owner and direction before ordinary driver
validation. Interface constructors may bind inputs. Reject virtual handles and
writable input views. R27 extends the direct-member rule for expressions. See the
[port trace](../../synth-rs/benchmarks/r26/connectivity.txt).

#### R21 structural connectivity

Consume slang's resolved formal bindings for positional, named, implicit
and wildcard connections and instance arrays. Keep elaborated input
conversions and declared bit order. Require matching widths on direct
output targets. Omit explicit open outputs. Reject missing required inputs,
implicit defaults and resolved multi-driver buses. Translate single-bit,
single-output buf, not, and, nand, or, nor, xor and xnor primitives to
ordinary expressions. Reject delays and drive strengths outside R29.

#### R22 storage and images

Retain M7 inference and proof for its registered read and enabled write
template. Outside R60, other supported one-dimensional stores expand to at most 4,096
packed register bits per store with R16 selectors. A single writer process
orders nonblocking updates. The last update to each selected bit wins.
Reject competing processes and cross-clock writes. Continuous reads observe
current Q. Registered reads sample old Q unless explicit forwarding or a
hold condition changes collision behavior. No implicit bypass is added.

The [store miter](../../synth-rs/benchmarks/r22/expanded.sv) places row
zero in bits 31 through 16 and row one in bits 15 through 0. Byte enable
zero selects the low byte of a row. A later whole-row write overrides both
lanes. Three 16-bit read registers implement read-first, write-first and
no-change. Compare all 80 state bits with disabled writes interpreted as
hold. This fixture proof supplements the M7 proof.

A standalone initial `$readmemh` on a read-only fixed array becomes a
constant driver. Require ascending zero-based rows up to 64 bits each,
4,096 bits total and exactly one fitting hex token per row in address
order. Resolve a sibling regular file of at most 65,536 bytes with an
ASCII alphanumeric, underscore, dot or hyphen basename ending in `.hex`.
Reject links, missing or excess words, X/Z, address directives and other
drivers. Writable startup state still requires M14 qualification.

#### R60 single-port SRAM boundaries

Keep R22's 4,096-bit register expansion limit. For larger indexed arrays
through 65,536 bits per bank, the native and slang Typed RTL paths support
one uninitialized unsigned array per leaf. Require zero-based power-of-two
depth of at least two, a direct scalar rising clock and one process.

```systemverilog
always @(posedge clk)
  if (req) begin
    if (we) mem[addr] <= (data & mask) | (mem[addr] & ~mask);
    else q <= mem[addr];
  end
```

The write value may also be direct input data or a private whole-wire
assignment of the same expression. Require the same address input on
every access, full-width data and mask inputs, direct scalar controls
and a whole registered output. Full writes use an all-ones mask. On a
requested write, each enabled bit takes the new input and every other
bit holds. On a requested read, Q samples the addressed word. Q holds
on writes and idle edges. There is no implied reset or power-up value.
Reject other access patterns on this path. In slang, a lone initial
conditional with no else and a provably false equality or inequality of
parameters or literals may be omitted. Active loaders still require a
supported form.

`Hardware.srams` records the source array, origin, dimensions, clock and
partition pins. Each bank adds five outputs (request, write, address,
data and mask) and one independent read-data input to the logic proof.
Verilog exports restore each bank as an instance of a synchronous model,
sharing the definition for equal shapes. The original public ports remain
unchanged. The SRAM models and R59 transparent storage are outside the
logic proofs, cell area and timing model. First-edge contracts and M7
wrappers cannot be combined with this path. Case reset qualification
remains available with the same R40 preconditions.

#### R61 SRAM transition equivalence

Before publishing a design with R60 banks, require a separate one-step
UNSAT result for each bank and check its connections in the completed
word netlist. Use the caller's SAT limits per bank. Report SAT with a
replayed counterexample as `E_EQUIV` and budget exhaustion as `E_LIMIT`.
Neither result authorizes export. Keep the successful query statistics
in `Hardware.srams[i].proof`.

The proof assumes two-state inputs, equal arbitrary prior arrays and
equal arbitrary prior registered outputs. At a rising edge, choose any
row and any bit position. Let `hit` indicate that the shared address
selects this row. Let `row` be its old bit and `other` the old bit of
the addressed row on a miss. For the selected lane, require

```text
word     = hit ? row : other
row_next = (request & write & hit & mask) ? data : row
q_next   = (request & !write) ? word : q
```

The [reference](../../synth-rs/crates/rtl-lower/src/sram/proof.rs)
uses nested conditional updates. Compare both next-state bits with the
store enable, load enable, write merge and read value expressions shared
with Verilog export. For an unmasked store, the reference replaces the
bit unconditionally on a write hit. Check that the implementation drives
all mask bits high. For masked stores, quantify the mask bit freely even
if the parent instance always writes full words.

This reduction requires R60's same-address accesses and lane-independent
operations. Check the direct clock, pin directions and widths, whole-wire
input copies and registered output connection. The two choices of `hit`
cover the selected row and every untouched row without enumerating the
array. Equality of all rows and Q is preserved by each edge, hence by
induction over any common input sequence from matching state. This result
does not establish startup independence, four-state behavior, clock gate
correctness, physical macro timing or equivalence of arbitrary SRAM RTL.

#### R62 settled latch and clock gate equivalence

Require a separate SAT query per R59 latch before publishing hardware.
Evaluate the original Typed RTL guard at both levels of its direct scalar
control. Compare this truth table with the enable expression used for
export. For one arbitrary lane, let `prior` be the common initial Q, and
let `c0, d0` and `c1, d1` be independent two-state control and data
samples. Each sample is observed after the latch has settled.

```text
q0 = guard(c0) ? d0 : prior
q1 = guard(c1) ? d1 : q0
```

Compare Q at both samples. Scalar control, whole-word assignment and
independent lanes extend this check to every bit. For the scalar
low-transparent latch followed by AND with the same clock, additionally
require the following four observations.

```text
g0   = c0 & prior
g1   = c1 & q0
rise = !c0 & c1 & d0
fall = c0 & !c1 & prior
```

The implementation computes each gated level from the settled Q and
detects edges by comparing levels. Thus the last low-phase D qualifies a
rise. Both high samples must have the same gated level even if D changes.
Check the completed partition's D, Q, control and gated-clock pins and
the original blocking or nonblocking assignment form. Trace source clock
connections through whole-wire copies and verify each gated DFF's clock
and edge. Continue to reject transparent feedback and cascades.

Require UNSAT under the caller's per-query limits and retain statistics
in `Hardware.latches[i].proof`. A replayed mismatch or incorrect binding
fails with `E_EQUIV`. Exhaustion fails with `E_LIMIT`. Equality at each
settled sample extends by induction from arbitrary matching prior Q.
No startup independence, four-state or delta-cycle equivalence, physical
glitch filtering, setup/hold margin or minimum pulse width is implied.

#### R63 storage cell binding

After `read_liberty`, synthesis, bitblast and AIG construction, use
`techmap [k] -storage FILE` to bind every R59 and R60 boundary. A plain
`techmap` retains the behavioral wrapper. The binding belongs to the
active mapped implementation. Remapping without the option clears it.
Word, bit and AIG exports retain their portable models.

The [storage library](../../synth-rs/examples/techlib/storage.cells) is a
whitespace-delimited companion to the logic library. Strip comments
starting at `#` and ignore blank lines. Each record supplies the contract,
cell name, unit area in logic library units, propagation delay, setup,
hold (all times in ps), then pin names in the order below. Require finite
nonnegative numbers, positive area and delay, distinct pins, unique cell
names and one definition per contract including dimensions. Cell and pin
names match `[A-Za-z_][A-Za-z0-9_$]*`. Reserve the top, logic wrapper and
loaded Liberty cell names.

| Contract | Pin roles in order | Binding |
| --- | --- | --- |
| `latch_high` | enable, D, Q | One cell per bit, transparent high |
| `latch_low` | enable, D, Q | One cell per bit, transparent low |
| `icg_low_and` | clock, enable data, held Q, gated clock | One low-transparent latch with integrated AND, both outputs required |
| `sync_bitmask_256x22` | clock, request, write, address, data, mask, Q | One R60 bank, exact depth × width encoded in decimal |

For a bank of depth D and width W, the address has log2(D) bits and
data, mask and Q each have W bits. Request, write and per-bit mask are
active high. Sample at the rising edge. Update Q on a requested read and
hold it on idle or write. No reset or initialization is implied.
Fail before replacing the previous map if any required contract is absent
or the library is invalid. Emit named connections and link the vendor's
modules externally. `stat` and `report_area` retain the logic breakdown and
add storage counts, unit costs, timing metadata and combined area.

The R61 and R62 proofs cover the declared contracts. The correspondence
of external modules and pin roles to those contracts is trusted. Check
the assembled simulation against RTL. Scalar timing metadata does not
establish storage timing closure or change the logic SAT queries.

#### R64 SG13G2 technology target

The [SG13G2 projection](../../synth-rs/benchmarks/r64/README.md) supplies
R63 contracts and structural bindings outside the generic mapper. The
logic projection uses combinational functions and cell areas from the
pinned 1.20 V, 25 °C corner. Rising-edge flops may use a feedback mux
for enable. Tie unused asynchronous and scan controls inactive. Preserve
both held Q and gated clock with a low latch and AND.

A storage contract still matches the exact logical shape. An explicitly
bound wider macro must preserve the address width, disable unused write
lanes, discard unused read lanes and charge the full physical area.
Disable write-through and BIST. For the 256×22 contract the 256×32
macro uses bits 21 through 0. The other qualified banks are 256×64
and 512×16. Require the flattened leaf inventory to reconcile with
the projected mapping area. The SAT boundary remains the declared
contract. Qualify both exports with the external functional models.

#### R65 external timing checks

The [OpenSTA runner](../../synth-rs/benchmarks/r65/README.md) consumes the
R64 flattened assembly and original PDK timing tables. Preserve root clock
connections to the low latch and each SRAM. Generate the gated clock from
the AND's clock input through its output. Propagate both clocks. Check the
gate's electrical load and report the latch's min and max data paths.
Require each cache bank's functional controls, address, write data and
read output to have timed paths. Verify static masks structurally.

A timing report cannot substitute for a functional equivalence proof.
The external scenario does not alter the CLI's edge-only STA subset.
Retain negative slack as a measured result and reject incomplete timing
coverage. Record the assumptions and netlist digest with each run.

#### R23 discrete clock events

[step_event](../../synth-rs/crates/passes/src/sequential/event.rs) takes
explicit state in ascending DFF identifier order and before/after input
vectors in declaration order, low bit first. Clocks are dedicated top-level
inputs. Settle new data against old Q. Asserted asynchronous reset wins
even between edges. On each configured edge apply synchronous reset,
then enable and the inferred data priority. Otherwise hold. All updates
commit together before outputs settle. Submit separate events for reset
release before or after an edge. No initial value follows from the event
schedule. M14 startup assumptions remain restricted to the qualified reset
protocol. Physical clock crossings, timing and metastability are excluded.

#### R24 masks and directives

Keep the two-state IR. For literal right operands of `==?` and `!=?`,
mask X, Z and ? positions out of both operands before comparison. For
`casez` labels expand Z and ? positions into exact labels, preserving
first-match order and R18 qualifier checks. Reject X in these labels.
Limit each pattern to 14 wildcard positions and 1,048,576 expanded label
bits within the shared 16,384 expansion budget. Outside R29, unknown data remains
unsupported even in dead source arms. The [decoder test](../../synth-rs/benchmarks/r24/tb_decode.sv)
records a four-state disagreement when an unknown input is forced to zero.

Allow valued `src` metadata without hardware effects. In direct source
buffers paired standalone `// synthesis translate_off` and
`// synthesis translate_on` lines may surround blank lines and literal
initial display messages containing ASCII letters, digits and spaces.
Preserve offsets while removing those diagnostics. Reject guarded hardware,
unbalanced guards and full_case or parallel_case assumptions.

#### R25 external configurations

The [configuration manifest and results](../../synth-rs/benchmarks/r25/README.md)
define the qualified source revisions, wrappers and target cells. Preserve
the stock library mapping failure for the enabled asynchronous-clear flop
and require equivalence with the specified additional cell.

#### R26 release evidence

The [sv2-1.0 profile](../../synth-rs/benchmarks/r26/README.md) binds
the inventory to per-frontend outcomes. A positive row requires simulation
and proof at its stated boundaries. A negative row must reproduce its
diagnostic and stage. Revalidate both configurations after any scope change.

#### R27 interface expressions and resolved connections

In the slang path, explicit input modport expressions read their bound
interface members through directional proxies. Explicit output aliases
must name a writable member. Keep reads of binding expressions distinct
from writes to their aliases.

A non-top `inout`, including a direct net modport member, connects
a whole packed net to an equally sized net of the same resolution kind.
Read the final bus value through an input and
export local contributions through separate outputs. Resolve all whole
continuous drivers of `wand` and `triand` by bitwise AND, and `wor` and
`trior` by bitwise OR. An ordinary wire needs a single driver. Require
a driver at the root of each bus. Charge one shared expansion unit per
redirected driver. Treat a directional input as an external driver.
A passive child need not contribute. Reject floating nets, mixed resolution, partial drives,
feedback, strength, X/Z and top-level inout pads. Only directed two-state
signals may reach published Typed RTL.

#### R28 independent memory ports and domain startup

Record separate direct rising-edge read and write clocks for the M7
wrapper. A write edge updates the selected row only when enabled. A read
edge samples the addressed old row. Coincident edges sample the same old
state, including at equal addresses. No edge implies hold. Check both
register clock identities against the contract and prove data and enables
for arbitrary state before publishing. The optional R28 4×8 macro uses
this exact contract and has no power-up guarantee.

The typed domain startup contract requires a distinct direct clock and
a declared synchronous reset polarity for every register. Hold all
declared resets active from startup until every clock has had at least
one rising edge. At this boundary every register has its constant reset
value regardless of edge ordering, repeated edges or initial state.
Equal state and shared subsequent inputs and events preserve equality.
Reject uncovered state and contradictory assumptions. Observations before
the boundary, physical crossings and analog RAM collisions are excluded.

#### R29 settled combinational observations

The slang-only `-settled` option observes binary primary inputs after all
events in an acyclic single-driver structural circuit have settled.
Reject procedural state, bidirectional and wired nets, high-impedance
drive strengths and unsupported timing controls. A continuous assignment
or gate may have explicit non-HighZ strengths and one unsigned integer
literal delay from 0 through 65,535 source time units. Neither affects
the final value of a single driver. No equivalence is claimed for pulses,
arrival times, unknown primary inputs or strength-sensitive consumers.

Track observable bits from each expression root through equal-width
bitwise AND and OR. A constant zero on the opposite AND operand or a
constant one on the opposite OR operand removes that bit from observation.
All other operand positions are required. A literal X or Z may be replaced
by a binary representative only where observation has been removed.
An observable unknown must fail even when two possible binary replacements
would happen to agree after reconvergent logic. No new IR values result.

In this mode the R24 diagnostic-only translation guards also accept
`synopsys` and `pragma` spellings with matching opener and closer.
No directive may discard a driver or introduce a synthesis assumption.

#### R30 processor and library qualification

The [R30 benchmark](../../synth-rs/benchmarks/r30/README.md) preserves
the existing IR and register boundary. Its 1,024 state bits cover PC and
x1 through x31. Instruction and load data are unconstrained primary inputs
during equivalence checking. The architectural trace supplies concrete bus
responses during simulation only.

Expand mapped cells from library truth tables and actual pin connections.
For a two-input function with a single minority row, AND the two literals
that select that row and complement the result if the row is zero.
The first pin selects the least significant row bit. Other functions use
Shannon expansion. Structural matches may guide SAT decisions only.
If unit propagation from a single decision A forces B at level one,
the solver can retain the implied clause (¬A ∨ B) after returning to
level zero. Charge both literals to the learned-literal budget and skip
caching if they do not fit. A simulation signature alone cannot justify
a clause. Exhausting a proof budget still prevents publication.

#### R32 inactive preprocessor branches

For direct slang input buffers, a rejected R24 or R29 marker triggers a
preprocessing pass with the project's compilation options. The adapter
reports same-buffer byte intervals from a conditional directive with
disabled tokens to the next conditional directive. Only whole lines inside
such intervals bypass marker checks. Preserve their bytes for slang to
preprocess during the actual import. Never infer inactivity from the name
or value of a macro alone.

The checks remain conservative when there are no disabled tokens, including
comment-only branches, or the interval cannot be established. Included files
can define macros but do not become direct buffers. Active hardware guards,
mispaired markers and synthesis assumptions remain unsupported. This changes
frontend acceptance only and leaves IR 0.3 unchanged.

#### R78 diagnostic guards and unused package returns

In the ordinary slang profile, recognize standalone paired
`// pragma translate_off` and `// pragma translate_on` lines in direct
buffers. For this extension require complete diagnostic syntax from slang
and full coverage of active, non-comment text. Accept the optional
VERILATOR conditional wrapper only with balanced boundaries. Use the
actual skipped ranges to establish inactivity. Reject macro invocations,
other directives, nesting, trailing hardware and partial statements.

The [R78 profile](../../synth-rs/benchmarks/r78/README.md) admits selected
immediate assertions and assumptions, direct initial assertion blocks
and direct concurrent assertion members. Restrict predicates and actions
to the checked read-only syntax and diagnostic system calls. Reject
updates, user calls, possible implicit calls and ambiguous ownership.
Retain an empty statement for a procedural diagnostic, preserve byte
offsets and never use its condition to restrict hardware or proof inputs.
The older literal display guards and settled rules remain separate.

A sized X/Z vector literal directly returned from an automatic package
function can remain outside the strict two-state check only if its name
appears exactly once across the expanded syntax trees, at the declaration.
Check every compilation unit, including calls folded during elaboration.
A repeated identifier conservatively disables this exception. Never
create a binary representative for the unknown return. This rule leaves
the IR, interface directions, pad ownership and clock contracts unchanged.

#### R34 integral membership expressions

Import the slang-resolved integral subject once. Use its common comparison
width and signedness after implicit conversions. Compare each scalar member
for equality, applying R24 wildcard masks only to literal set members.
Lower `[lo:hi]` to `(value >= lo) && (value <= hi)`. Runtime bounds are
permitted. A reversed interval is empty. A single `$` endpoint omits the
corresponding comparison. Combine the one-bit tests with a balanced OR tree.

Charge one unit per member or interval against the shared 16,384 expansion
limit regardless of interval cardinality. Reject unpacked set operands,
tolerance ranges and observable unknowns in bounds. This expression form
preserves the existing IR and the separate R18 rules for `case inside`.

#### R36 runtime case labels

For qualified cases with runtime integral labels, slang emits
`StmtKind::CheckedCase` with a `CaseCheck` qualifier. Ordinary `Case` keeps
its constant-label contract. Type-check every label against the selector.
Evaluate selector and labels in the incoming environment after preceding
blocking writes. OR the equality tests within each arm and preserve
first-match order across arms.

| Qualifier | Reject simultaneous matches in distinct arms | Require a match without default |
| --- | --- | --- |
| `unique` | yes | yes |
| `unique0` | yes | no |
| `priority` | no | yes |

An explicit empty default counts as a default. An unmatched `unique0`
without a default preserves the incoming environment and normal latch
checks. A final arm may supply the fallback when coverage is required.

Before publishing the word design, extract each required predicate cone
from the completed drivers and bitblast it with equivalence checking.
Query SAT for any required exclusion or coverage violation over binary
inputs and arbitrary register outputs, subject to the R39 execution path.
No protocol or reachable-state assumptions constrain this query. Only UNSAT discharges
the obligation. Replay a SAT witness on the predicates and report
`E_UNSUPPORTED` at the case. Propagate proof limits as `E_LIMIT`.
The checking circuit stays outside the emitted hardware.

#### R37 guarded loop indices

While importing expanded loops, resolve an unqualified procedural `if`
whose guard slang folded to binary bits for this iteration. Any set bit
selects the true branch. All zeros select the else branch or an empty
statement. Import only the selected branch into typed RTL, before resolving
read or write indices. Restore the enclosing loop context after nested loops.

Keep ordinary bounds checks on selected paths. Runtime guards retain both
branches and their existing range checks. Qualified decisions retain their
proof requirements. This rule does not suppress slang elaboration errors.

#### R38 independent register lanes

For a packed signal written by multiple edge processes, collect the static
write intervals of each process, including both reset and normal paths.
Use normalized offsets after flattening fixed arrays. Merge touching or
overlapping intervals of the same process. Require a complete partition.
Reject overlap across processes with `E_MULTIDRIVER` and uncovered bits
with `E_UNDRIVEN`. A single writer retains its whole register. Dynamic
memory addressing retains its existing checks. Continuous and clocked
writers cannot share a word.

Emit one DFF per contiguous owned interval with its process clock, edge,
enable and reset. All processes read the same pre-edge word. Apply writes
in source order to each process's pending value, then extract its owned
intervals. Concatenate Q intervals from highest to lowest offset and
restore declared signedness. The assembled word keeps the signal's bit
correspondence. Only lane DFFs contribute state.

Collect constant reset writes in source order. Every asynchronously
reset lane must have a constant for every owned bit. Otherwise reject
with `E_RESET`. Partial synchronous assignments can use ordinary next-state
logic. A reset in one process never changes another process's lanes.

#### R39 path-sensitive case checks

Keep the static fast path for qualified cases whose obligations are
already established. Emit `CheckedCase` for unresolved constant labels
as well as runtime labels. Check the conjunction of the execution path
and the R36 violation predicate. A case cannot use its own matches as
path assumptions.

- Capture each enclosing test before executing its branches. Require the
  test for the then branch and its negation for the else branch.
- Enter a case arm only on a hit and a miss for every earlier arm.
  Enter the default only if all arms miss. Apply these constraints to
  nested checks even when the last arm supplies the mux fallback.
- Exclude paths that returned earlier in a block. A return inside a
  subroutine does not constrain the caller after that call.
- When reset inference extracts an outer reset branch, require inactive
  reset for the else body. Statements before the reset test remain
  unconditional with respect to that test.

Include all match and path wires in the proof cone. Verify bit lowering
and replay SAT witnesses against the path and arm predicates. Report the
case location and two matching arm locations for overlap. Preserve the
caller’s proof limits. The emitted datapath and latch rules are unchanged.

#### R40 sequential case invariants

Ordinary lowering retains R39 arbitrary-state semantics. The typed API
`lower_with_case_reset` and the CLI option `-case-reset PORT high|low`
allow case proofs after the named asynchronous reset is asserted and
settled before execution. Validate the scalar input and active polarity.
This contract is separate from the whole-design startup independence
proof. It cannot be combined with `-assume-reset` or `-assume-domain`.

After a replayed violation, a case may use one inductive relation
`valid => left == right` only under the following conditions.

1. The valid register resets asynchronously to zero under the stated
   contract. The two distinct copies share data, enable, clock and
   edge. Both lack resets or both have identical asynchronous resets
   on the startup pin with the specified polarity and the same exact
   reset value. A mixed or independent reset disqualifies the pair.
   The valid register is distinct and uses that clock and edge too.
2. SAT proves that the case path implies validity for arbitrary state.
   For enabled copies, SAT also proves that an invalid register loading
   a true valid bit implies the common enable. Include the valid register's
   own enable in the transition premise. Unconditionally loaded copies
   agree after every edge.
3. Equality persists on a hold and follows from common data on a load.
   Reset reestablishes the base case. Recheck the original case with the
   two inputs tied in its proof cone and require UNSAT.

The implication checks may replace logic ten levels upstream with
independent inputs, retaining shared wire identities. This overapproximation
can reject a proof. The case query itself retains its full cone. Propagate
proof limits and retain the original violation if no candidate succeeds.
Record reset, polarity, valid, both Q wires and case span in
`Hardware.case_invariants`. Keep the emitted registers and datapath
unchanged and carry the reset contract into Verilog exports.

#### R47 combinational lane ownership

When a continuous assignment or child output drives a static part of a
packed variable, or multiple combinational processes target that variable,
lower it using normalized bit offsets. A process owns the union of its
static write windows across all branches. Repeated writes in that process
follow blocking order. Distinct drivers must have disjoint ownership,
even when their conditions are mutually exclusive.

Every owned bit must have a definite value on every exit. A read of an
owned bit must follow a definite assignment on every path to the read.
Both violations produce `E_LATCH`. A read spanning multiple owners uses
the latest local values and the external wires in source bit order.
Only owned bits drive the final lanes. The ordinary netlist checks reject
multiple drivers, undriven consumed bits and combinational cycles.
A single combinational process with no other drivers retains the whole
word assignment requirement. R38 clocked partitions remain separate.

#### R48 undriven data

During typed lowering the word builder may defer the missing-driver
diagnostic until it checks observability. Validate references, widths,
driver conflicts and cycles on the entire graph first. In topological
order, track dependencies on undriven wires. A mux can discard such an
arm when its selector is a proven constant choosing the other arm.
Preserve the result width and signedness. One-bit literals, copies,
inversion, reduction OR, equality, AND, OR and muxes with known selectors
can establish constants. Inputs and register outputs remain unknown.

Reject any remaining undriven dependency at a top port, a register pin
(including enable, clock and reset), a runtime case match or its path
guard with `E_UNDRIVEN`. Remove unobservable floating wires and dependent
cells from the graph and their entries from source bit correspondence.
Retain surviving IDs and validate the resulting netlist normally.
Ordinary word construction and standalone validation still require a
driver for every non-input signal. No undriven bit receives a tie-off.

#### R49 compound assignments

For an untimed blocking update on a named integral variable, the slang
adapter exports an ordinary assignment with a binary expression. Supported
operators are `+=`, `-=`, `*=`, `/=`, `%=`, `&=`, `|=`, `^=`, `<<=`, `>>=`,
`<<<=` and `>>>=`. The elaborated binary operator must match the compound
operator. Preserve the implicit conversions around the captured lvalue
read, the other operand and the result. Resolve the read against the
blocking environment immediately before this statement. Repeated updates
therefore see each preceding write, including on the right-hand side.

The normal operand, divisor, width and resource checks still apply.
Reject a read without a definite value. Reject selected and concatenated
targets because the adapter does not capture their addresses for reuse.
This feature adds no IR variant and does not change nonblocking updates.

#### R50 fixed unpacked array patterns

For fixed unpacked arrays with packed integral leaves, the slang frontend
accepts positional, keyed, defaulted, replicated and nested assignment
patterns as values. Slang resolves the keys and converts values to the
element type. Its structured array elements arrive in increasing index
order. Reverse those elements for descending bounds. Positional and
replicated lists already follow declaration order. Normalize each nested
dimension separately using the R16 layout.

Require one converted element per position, or a nonempty repeated group
that divides the declared element count exactly. Each element width must
equal the flattened width of one position. Concatenate elements with the
leftmost position most significant. A replication repeats the entire
group in order. Restore element signedness on reads. The ordinary blocking
and nonblocking rules, 65,536-bit flattened width limit, two-state checks
and M7 memory proof requirements still apply. Dynamic and associative
arrays remain unsupported.

### 3.7 Validation and publication

1. **Validate the imported design.** Check every ID and span, unique
   ownership, hierarchy and bindings, type dimensions, operand signatures,
   conversion chains, indices, target types, statement trees and expression
   acyclicity. Reject unknown variants and unresolved objects. Only validated
   immutable designs may enter shared lowering.
2. **Check synthesis eligibility and lower.** Apply the same subset and
   limits to both paths. Track writes, detect conflicting or missing drivers,
   enforce combinational coverage, infer controls and memory, and flatten
   using section 4.4. Lower conversions with legal section 4.2 operations.
   A word `copy` cannot change signedness. Preserve a mapping from instance,
   signal and bit to the resulting word boundary for proof and diagnostics.
3. **Validate before publication.** Enforce section 4.5 including cycle
   checks. Initialized state requires the explicit section 9.12 assumption
   and successful proof. Preserve the proof and assumption with the result.
   Run all applicable memory and downstream equivalence checks unchanged.

Report failures per section 1.5 using the originating span and instance
context. A producer unable to represent a construct MUST report
`E_UNSUPPORTED` or a more specific error. A broken internal invariant is
`E_INTERNAL`. No failure may publish a partial design or netlist.

#### R6–R7 correspondence and proof boundary

`rtl_lower::lower`, `lower_with_limits` and `lower_with_reset` accept only a borrowed
`ValidatedDesign`. Each returns hardware with a source signal and bit map.
For structural unpacked arrays use the distance from the right bound
times the packed element width plus the element bit offset. Split only
accessed lanes. See the R76 structural array rules below. Map synchronous
memory rows by array ID and logical address. Verify the memory miter before
publication. Initialized state requires the qualified entry point, which
returns the proof alongside the hardware. Its caller MUST retain and
enforce the first-edge assumption.

#### R76 structural unpacked arrays

A continuous assignment or child output to an unpacked variable element
selects structural wiring for the array. Use the same lane representation
as unpacked nets, without changing the declared signal kind. The existing
`Target::Element`, `ExprKind::Element` and `WritePart` carry the index,
packed offset and width. No new IR record is required.

- Structural writes MUST have constant in-range indices. Normalize by the
  declared right bound before checking ownership. Disjoint packed slices
  may share an element. Reject overlapping drivers even if the indices
  have different expression IDs or literal widths. Reject mixed procedural
  and structural writers, initializers, undriven reads and combinational loops.
- Static access uses unsigned elements and the existing 65,536-bit packed
  limit. A runtime read of an unflattened structural array requires a
  zero-based depth of 2, 4, 8, 16 or 32, an unsigned address of exactly
  log2(depth) bits and at most 4,096 data bits. Select rows in logical
  address order using a balanced mux tree. All selectable bits must be
  driven. A producer that already flattened the array follows packed rules.
- A structural read is combinational. The array adds no storage, latency,
  implicit initialization, byte mask or collision priority. In the
  [R76 bank](../../synth-rs/benchmarks/r76/bank.sv), explicit enabled
  registers write a full word on the rising write edge. The read register
  samples the old row on a rising read edge, including coincident writes,
  and holds otherwise. Prior register contents are arbitrary.
- Preserve the register implementation for structural banks. Only a
  separately qualified synchronous RAM may use macro export. Reject
  unsupported geometry or ambiguous writers without inferring another
  memory contract or selecting a winning driver.

#### R4 publication boundary

`Design` is the mutable builder. `validate()` checks its current state.
`finish()` consumes it and MUST check the complete design before returning
a `ValidatedDesign`. The wrapper exposes only shared access to the original
records. Shared lowering MUST require this wrapper as its input.

Validation replays checked construction in dependency order. Within a
table, operands MUST precede users. A cycle necessarily contains a forward
or self-reference and fails with `E_REF`. Check locations and types before
hierarchy, declarations and ports. Then check expressions, initializers and
targets before connections and drivers. Finish with statements, process
ownership and derived metadata. Each statement MUST be reachable from
exactly one process. A structurally valid design still has to satisfy the
synthesis and proof obligations in steps 2 and 3.

### 3.8 Example and debug dump

A deterministic text dump SHOULD show hierarchy, types, IDs, ordered
statements, controls and conversion steps. Assign display IDs by stable
traversal, never by native address. The dump is diagnostic only. Equivalent
producers may allocate different IDs or fold different constant subtrees.
The [R4 golden dump](../../synth-rs/crates/rtl-ir/tests/golden/accumulator.rtl)
uses table order with local indices. It preserves all list order and
excludes process-local owner tokens. The fixture is constructed with the
builder and checked against this text across independent builds.

For `logic [7:0] a, b;` and `logic [8:0] q;`, consider the following process
with unsigned one-bit inputs `clk`, `rst_n` and `en`.

```systemverilog
always_ff @(posedge clk or negedge rst_n)
    if (!rst_n) q <= '0;
    else if (en) q <= a + b;
```

An illustrative dump uses `uN` for unsigned width N and `nba` for a
nonblocking assignment.

```text
%0 = zero_extend a : u9
%1 = zero_extend b : u9
%2 = add %0, %1 : u9
%3 = logical_not rst_n : u1
%4 = bits 000000000 : u9
always_ff [rising clk, falling rst_n] {
    if %3 { nba q, %4 }
    else { if en { nba q, %2 } }
}
```

Both extensions precede the addition. With reset inactive and enable high,
255 plus 1 loads 256 at the rising edge. Otherwise the register holds when
disabled, and asserted asynchronous reset clears it regardless of enable.

### 3.9 Acceptance evidence

- Test each producer against known values for carry, mixed signs, truncation,
  ascending ranges, nested packed dimensions, distinct parameter instances
  and both port conversion directions. Destroy frontend storage before
  traversing and lowering the imported design.
- Check blocking read-after-write, nonblocking swaps and priority, missing
  assignments, both reset event orders, qualified initialization and memory
  collisions. Include malformed IDs, cycles, invalid steps, unsupported
  four-state behavior and unproven select bounds as negative fixtures.
- During migration compare the direct native path with the shared path.
  When slang is available compare both producers on their common subset.
  Match ports and state by explicit correspondence, then check the lowered
  Boolean boundaries under section 8.3. Record assumptions and any unmatched
  state. A missing correspondence or inconclusive result cannot establish
  equivalence.
- Retain independent Icarus comparisons of original RTL and emitted hardware.
  A shared lowering error can affect both paths identically. Neither matching
  dumps nor SAT between two lowered designs proves source-language compliance.

---

## 4. Layer 2: Word-level netlist

A word-level document (`kind: "word_netlist"`) represents **one flattened top
module**. Hierarchy, module instances, parameters, and generate constructs MUST
be gone by the time the document is valid. A design with multiple roots MAY be
represented by separate documents; every synthesis operation targets one top.

### 4.1 Document and module structure

```text
WordDesign {
  ir_version: "0.3",
  kind: "word_netlist",
  module: Module
}

Module {
  name: string,
  ports: [Port],          // source port order preserved
  signals: [Signal],
  cells: [Cell],
  memory?: SyncMemory,
  span?: SourceSpan
}

Port {
  name: string,
  direction: "input" | "output",
  signal: SignalId,
  span?: SourceSpan
}

Signal {
  id: SignalId,           // unique in this module
  name: string,
  width: u32,             // >= 1
  signed: bool,
  span?: SourceSpan
}

Cell {
  id: CellId,             // unique in this module
  kind: "const" | "unary" | "binary" | "compare" | "mux" | "slice" | "concat" | "extend" | "dff",
  span?: SourceSpan,
  origin?: SourceSpan,
  ...kind-specific fields
}
```

- Port directions are only `input` and `output`; `inout` is rejected.
- A signal MAY be referenced by at most one port. The port's signal determines
  its width and signedness. Input ports are externally driven and MUST NOT have
  any internal driver. Output ports and internal signals MUST have exactly one
  internal driver (a cell output). Every declared signal is subject to these
  rules even if it has no loads.
- The `wire`/`reg`/`logic` distinction from source is not retained as state
  semantics: state exists only through `dff` cells. The word layer has no
  separate alias/assign wire; a continuous assignment or port passthrough is
  represented by a cell (usually `copy`).
- A word signal is indivisible for driver legality: one cell drives all `W`
  bits of the signal. Partial bit drivers require lowering to the bit layer.

#### Synchronous memory contract (0.3)

The optional word module field `memory` records the semantics of one
lowered 1R1W array. Version 0.3 replaces `clock` with `read_clock` and
`write_clock`. For a shared clock, set both to the old ID. These fields and
`read_address`, `write_address`,
`write_data`, `write_enable` and `read_data` are signal IDs for direct
unsigned ports. Only `read_data` is an output. Both clocks and write enable are single bits. The `entries` vector contains distinct unsigned
register Q signal IDs in numeric address order. Its length is 2, 4, 8, 16
or 32. Both addresses have exactly log2(length) bits. All entries and
both data ports have identical width in 1..32.

Rows use the rising edge of `write_clock`. The output uses the rising
edge of `read_clock`. Neither port has reset. Initial values
are arbitrary. The separate read register always loads the old entry at
`read_address`, including on collisions. Entry i loads `write_data` iff
`write_enable && write_address == i`, otherwise it holds. Ordinary word
cells implement these equations. Structural validation checks shape and
register controls. The lowering miter MUST independently check their
functions using shared arbitrary Q values. No memory opcode is required.

### 4.2 Combinational and sequential cell catalogue

In the tables below, `Wa`/`Wy` denote the input/result widths and all signal
widths must satisfy the stated equalities exactly. "Unsigned 1" means width 1
with `signed = false`. Outputs named `y` or `q` are signal IDs driven by the
cell. Every cell has exactly one output.

#### `const`

| Field | Rule |
| --- | --- |
| `y` | Result signal; width `Wy >= 1`, any signedness |
| `bits` | String of exactly `Wy` `'0'`/`'1'` characters, MSB first |

Semantics: `y[k] = bits[Wy-1-k]` (bit 0 is LSB). No input operands.

#### `unary`

| Field | Rule |
| --- | --- |
| `op` | `copy`, `not`, `neg`, `red_and`, `red_or`, `red_xor`, `red_nand`, `red_nor`, `red_xnor`, `logical_not` |
| `a` | Input signal ID |
| `y` | Output signal ID |

| Op | Width rule | Signedness rule | Semantics |
| --- | --- | --- | --- |
| `copy` | `Wy = Wa` | `y.signed = a.signed` | `y = a` bit-for-bit |
| `not` | `Wy = Wa` | `y.signed = a.signed` | bitwise complement |
| `neg` | `Wy = Wa` | `y.signed = a.signed` | two's-complement negation modulo `2^W` |
| `red_and` | `Wa >= 1`, `Wy = 1` | `y` unsigned | AND of all bits of `a` |
| `red_or` | `Wa >= 1`, `Wy = 1` | `y` unsigned | OR of all bits of `a` |
| `red_xor` | `Wa >= 1`, `Wy = 1` | `y` unsigned | XOR parity of all bits of `a` |
| `red_nand` | `Wa >= 1`, `Wy = 1` | `y` unsigned | inverted `red_and` |
| `red_nor` | `Wa >= 1`, `Wy = 1` | `y` unsigned | inverted `red_or` |
| `red_xnor` | `Wa >= 1`, `Wy = 1` | `y` unsigned | inverted `red_xor` |
| `logical_not` | `Wy = 1` | `y` unsigned | `1` iff every bit of `a` is `0` |

#### `binary`

| Field | Rule |
| --- | --- |
| `op` | `add`, `sub`, `mul`, `and`, `or`, `xor`, `xnor`, `shl`, `shr_logical`, `shr_arith` |
| `a`, `b` | Input signal IDs |
| `y` | Output signal ID |

| Op | Width rule | Signedness rule | Semantics |
| --- | --- | --- | --- |
| `add`, `sub`, `mul` | `Wa = Wb = Wy = W` | `y.signed` explicit; bits independent of signedness | modulo `2^W` arithmetic |
| `and`, `or`, `xor`, `xnor` | `Wa = Wb = Wy = W` | `y.signed` explicit; bits independent | bitwise logic |
| `shl`, `shr_logical` | `Wa = Wy = W`, `Wb = A >= 1` | `y.signed = a.signed`; shift amount `b` is interpreted unsigned | shift by integer value of `b`; if amount `>= W`, result is all zero |
| `shr_arith` | `Wa = Wy = W`, `Wb = A >= 1` | `a.signed = true`, `y.signed = true` | arithmetic right shift; if amount `>= W`, every result bit equals `a[W-1]` |

Word cells for division, remainder, power, wildcard equality and other
unlisted operations MUST be rejected under `ir_version: "0.3"`. R17 handles
bounded division, remainder and power in the slang importer by expanding
them before word lowering. The elaborator inserts width extensions before
arithmetic to satisfy the equal-width rule.

#### `compare`

| Field | Rule |
| --- | --- |
| `op` | `eq`, `ne`, `lt`, `le`, `gt`, `ge` |
| `a`, `b` | Input signal IDs, `Wa = Wb = W >= 1`, and `a.signed = b.signed` |
| `y` | Output signal ID, `Wy = 1`, unsigned |

`eq`/`ne` are bitwise equality/inequality. `lt`/`le`/`gt`/`ge` are unsigned
comparisons when operands are unsigned and two's-complement signed comparisons
when operands are signed. Mixed-signedness comparisons are rejected; the front
end must make both operands the same signedness explicitly.

#### `mux`

| Field | Rule |
| --- | --- |
| `sel` | 1-bit unsigned select signal |
| `t`, `f` | Input signal IDs; `Wt = Wf = Wy = W >= 1` |
| `y` | Output signal ID; `y.signed` explicit |

Semantics: `y = sel ? t : f` (select 1 chooses `t`). Selector truthiness is
already reduced to one bit by elaboration.

#### `slice`

| Field | Rule |
| --- | --- |
| `a` | Input signal, width `Wa` |
| `lsb` | Integer `0 <= lsb` |
| `width` | Integer `R >= 1`, with `lsb + R <= Wa` |
| `y` | Output signal, `Wy = R`, unsigned |

Semantics: `y[k] = a[lsb + k]` for `0 <= k < R`. A constant part-select is a
`slice`; variable indexing must be lowered to a mux network by elaboration.

#### `concat`

| Field | Rule |
| --- | --- |
| `parts` | Nonempty list of input signal IDs ordered **MSB-first** |
| `y` | Output signal, `Wy = sum(part widths)`, unsigned |

Semantics: the first part occupies the most-significant bits and the last part
the least-significant bits.

#### `extend`

| Field | Rule |
| --- | --- |
| `kind` | `zero` or `sign` |
| `a` | Input signal, width `Wa` |
| `y` | Output signal, width `Wy > Wa` |
| Signedness | `zero`: `y` unsigned; `sign`: `a.signed = true` and `y.signed = true` |

`zero` fills upper bits with 0. `sign` replicates `a[Wa-1]` into all upper
bits. Equal-width extension is a no-op and SHOULD be omitted rather than
emitted.

#### `dff`

| Field | Rule |
| --- | --- |
| `d` | Data input signal, width `W >= 1` |
| `q` | State output signal, `Wq = W`, `q.signed = d.signed` |
| `clk` | Clock signal, width 1 unsigned, direct module input |
| `clk_edge` | `posedge` or `negedge` |
| `reset_kind` | `none`, `sync`, or `async` |
| `rst?` | 1-bit unsigned reset signal; present iff `reset_kind != none` |
| `reset_active?` | `high` or `low`; present iff `reset_kind != none` |
| `reset_value?` | Bit string of length `W` (MSB first); present iff `reset_kind != none` |
| `en?` | Optional 1-bit unsigned active-high enable signal |

Semantics follow section 2.4: reset dominates; async reset acts independently
of clock; otherwise at the active clock edge, `q <= en ? d : q` when reset is
inactive, or `q <= d` if enable is absent. If `reset_kind == none`, `q` holds
its prior state between edges and has no implicit power-up value. The cell's
`clk`, `rst`, and `en` signals are ordinary loads for driver validation, except
that `clk` (and an async `rst`) must be driven directly by a module input port.
A word `dff` is the **only** sequential word cell and contains no other logic.

### 4.3 Process lowering rules

- **`always_comb`.** The block is evaluated as a combinational dataflow network.
  Every variable assigned by the block MUST be assigned on every control path,
  counting a top-of-block default assignment as covering later paths; otherwise
  the tool MUST report `E_LATCH`. Reads of a variable before its covering
  assignment are also `E_LATCH` unless the read is of a value driven outside the
  block. Conditions reduce to a 1-bit unsigned value by nonzero truthiness.
  `if` lowers to `mux`; `case` lowers to a priority mux chain in item order,
  including the `default` arm. For a `case` without `default`, preserve the
  incoming values on a possible missing match. Drop the unmatched path
  only after proving full selector coverage. Incomplete assignments on
  observable paths produce `E_LATCH`. A variable assigned by `always_comb` MUST NOT be driven by another
  process, continuous assignment, or cell, and MUST NOT be assigned in
  `always_ff`.
- **`always_ff`.** Supported blocks have exactly one clock edge and may
  include one asynchronous reset edge as specified in section 2.4. A second
  event must match the outer reset guard and polarity, with constant reset
  values for all registers. Delays and additional events are unsupported.
  State updates must be nonblocking
  assignments to variables that are not driven elsewhere. Each such variable
  becomes a `dff` output; RHS expressions become combinational cells feeding
  `d`. Reset and enable patterns accepted by the subset map to the explicit
  `dff` fields; unsupported patterns produce `E_RESET`/`E_STATE`/`E_UNSUPPORTED`
  and MUST NOT be silently approximated. Blocking assignments inside
  `always_ff` are unsupported unless the approved subset explicitly defines
  them for temporary combinational logic.
- **Continuous assignments.** Lower to combinational cells. Multiple assignments
  to the same signal are a multiple-driver error, even if bit ranges happen to
  be disjoint, unless the subset explicitly defines disjoint bit-range drivers
  (then they must be lowered to a bit-layer bus split before validation).
- **Constants and expressions.** All condition values, case patterns, and
  bit-select indices in synthesizable control must be resolved by elaboration.
  Variable bit/part selects and variable shifts must be lowered to mux/shift
  cells; no dynamic indexing remains in the word netlist.

### 4.4 Parameters, generate, hierarchy, and flattening

- Parameters/localparams MUST be evaluated to constants before cells are built.
  Parameter overrides, expression evaluation, recursion detection, width
  truncation diagnostics, and elaboration order are elaboration duties
  (`E_PARAM` on failure).
- Generate loops/conditions MUST be unrolled using constant values. The result
  may create many signals/cells; an implementation limit MUST error with
  `E_LIMIT`, not partially elaborate.
- Every module instance MUST resolve to a defined module in the input (no
  implicit black boxes in the synthesizable subset). Recursive instantiation
  and missing modules produce `E_HIER`. Port connections are resolved by name/
  position per the subset and become `copy` cells or direct signal wiring at the
  bit boundaries; flattening MUST preserve width/signedness conversions
  explicitly.
- After elaboration, the word document contains one module with no instances,
  no parameters, and no generate constructs. Flattened names MUST be
  deterministic and collision-free; escaping rules belong to the emitter, not
  to connectivity.

### 4.5 Word-level invariants

A `word_netlist` is valid only if all of the following hold:

1. `ir_version` and `kind` are correct; `module`, port, signal, and cell IDs are
   unique and every reference resolves to the correct namespace.
2. Widths are `>= 1`; `const`, `dff` reset bits, and all cell typing rules in
   section 4.2 hold; slice bounds and concat sums are valid.
3. Ports are `input` or `output` only; every input has no internal driver; every
   output and internal signal has exactly one driver (word-granular); no signal
   has more than one port.
4. Every combinational cell's operands are connected; every used signal has a
   valid driver; no undriven or multiply driven signal exists.
5. Sequential state exists only in `dff` cells. Every `dff` satisfies the clock,
   reset, enable, and priority policy of section 2.4, including direct-port
   clocks and direct-port asynchronous resets.
6. The combinational dependency graph (all cells except `dff`; edges from input
   operands to result) is acyclic. Edges through `dff` are sequential cuts and
   do not create combinational cycles. Any other cycle is `E_LOOP`.
7. No latches exist (`E_LATCH`), no `inout`/tri-state exists, and no unsupported
   opcode or construct exists.
8. Ports are `input`/`output` with at least one driver path; an input port with
   no loads is legal, an output port with no driver is `E_UNDRIVEN`.

A deterministic topological order of combinational cells SHOULD be computed by
the validator and recorded in debug output to aid reproducibility.

---

## 5. Layer 3: Bit-level netlist

A bit-level document (`kind: "bit_netlist"`) is one flattened module made only
of 1-bit wires and bit primitives. Word types, arithmetic cells, and implicit
conversions MUST NOT appear.

### 5.1 Document structure

```text
BitDesign {
  ir_version: "0.3",
  kind: "bit_netlist",
  module: BitModule
}

BitModule {
  name: string,
  ports: [BitPort],       // LSB-first within each port
  bits: [Bit],            // 1-bit nets
  cells: [BitCell]
}

BitPort {
  name: string,
  direction: "input" | "output",
  bits: [BitId]           // index 0 is LSB; width = bits.length >= 1
}

Bit {
  id: BitId,
  name: string,
  span?: SourceSpan,
  origin?: SourceSpan
}

BitCell {
  id: CellId,
  kind: "const0" | "const1" | "buf" | "not" | "and2" | "or2" | "xor2" |
        "nand2" | "nor2" | "xnor2" | "mux2" | "dff",
  span?: SourceSpan,
  origin?: SourceSpan,
  ...kind-specific fields
}
```

Every cell has exactly one 1-bit output named `y`, except `dff` whose output is
`q`. All input operands are bit IDs. Bit IDs are unique and are not reused
within the document. Port bits are ordered LSB first (index 0 is the least
significant bit of the port); a scalar port has a one-element list.

### 5.2 Bit primitive catalogue

| Kind | Operands | Output | Semantics |
| --- | --- | --- | --- |
| `const0` | none | `y` | constant 0 |
| `const1` | none | `y` | constant 1 |
| `buf` | `a` | `y` | `y = a` |
| `not` | `a` | `y` | `y = !a` |
| `and2` | `a`, `b` | `y` | `y = a & b` |
| `or2` | `a`, `b` | `y` | `y = a | b` |
| `xor2` | `a`, `b` | `y` | `y = a ^ b` |
| `nand2` | `a`, `b` | `y` | `y = !(a & b)` |
| `nor2` | `a`, `b` | `y` | `y = !(a | b)` |
| `xnor2` | `a`, `b` | `y` | `y = !(a ^ b)` |
| `mux2` | `sel`, `t`, `f` | `y` | `y = sel ? t : f` |
| `dff` | `d`, `clk`, `rst?`, `en?` | `q` | 1-bit state element |

A `dff` has:

| Field | Rule |
| --- | --- |
| `d` | 1-bit data input bit ID |
| `q` | 1-bit state output bit ID |
| `clk` | 1-bit clock bit ID, driven directly by a module input port |
| `clk_edge` | `posedge` or `negedge` |
| `reset_kind` | `none`, `sync`, or `async` |
| `rst?` | 1-bit reset bit ID; present iff `reset_kind != none` |
| `reset_active?` | `high` or `low`; present iff `reset_kind != none` |
| `reset_value?` | `0` or `1`; present iff `reset_kind != none` |
| `en?` | optional 1-bit active-high enable bit ID |

Reset/enable semantics and priority are exactly section 2.4. Async reset MUST
be driven directly by a module input port (the bit at the reset port output is
the same net or has no intervening logic). There is no `initial` state, no
latch primitive, no multi-bit primitive, and no `inout`.

### 5.3 Bit numbering and lowering from words

- Bit index `0` is the LSB everywhere: word signal of width `W` maps to a list
  of `W` bit IDs ordered `[bit0, bit1, ..., bit(W-1)]`; port lists use the same
  order; `slice` output bit `k` is source bit `lsb + k`; `concat` parts are
  placed MSB-first as in section 4.2.
- Every word signal gets `W` bits. Word ports become `BitPort`s with the same
  direction and width; the original port grouping and name are retained.
- Constant words become `const0`/`const1` drivers per bit. Every `copy` becomes
  `buf` (or direct bit identity), `not` becomes per-bit `not`, bitwise binary
  ops become per-bit gates, reductions become trees of the corresponding gates
  with the required output inversion, and `mux` becomes per-bit `mux2` with the
  same select bit.
- Arithmetic, comparison, shift, extension, and variable indexing are lowered
  to bit-primitive networks whose two-state output equals the word-cell
  semantics in section 4.2. The implementation may choose ripple-carry,
  prefix, or array structures; any choice MUST preserve modulo-`2^W`
  arithmetic, signed comparison, shift out-of-range rules, and zero/sign
  extension. Each generated internal bit MUST have exactly one driver and a
  unique deterministic name or ID.
- A word `dff` of width `W` becomes `W` bit `dff`s. All share the same `clk`,
  clock edge, reset kind/polarity (if present), reset value per bit from the
  word reset string, and `en` signal lowered to a 1-bit control. The per-bit
  D inputs are the lowered data bits; outputs form the word Q. Control loads may
  fan out to all `W` DFFs.
- The lowerer MUST preserve original and generated source origin information
  where available and MUST NOT drop state or change reset polarity/edge.

### 5.4 Bit-level invariants

1. All bits are 1-bit; all cells are in the primitive catalogue; no word cells
   or parameters remain; every operand/output reference resolves.
2. Every module input bit is driven externally; every module output bit and
   every internal bit has exactly one driver among primitive outputs. Every
   connected input operand and every output bit is driven; no floating inputs.
3. The combinational graph (all primitive inputs to outputs, cutting at `dff`
   outputs `q`) is acyclic. A path from a `dff` `q` through combinational logic
   back to its own `d`/`en`/`rst` is legal sequentially (feedback via state) but
   must not form a combinational cycle. A combinational cycle is `E_LOOP`.
4. Each DFF satisfies the clock/reset/enable policy; clocks and async resets
   are direct module inputs; there are no latches or unsupported state cells.
5. Cell IDs and bit IDs are unique and stable within the document; the
   combinational cell list MUST be emitted in a topological order (the validator
   computes and can enforce one; consumers MUST NOT assume input list order
   alone proves acyclicity).
6. Constants are explicit `const0`/`const1` cells; no implicit tie-offs.

---

## 6. Layer 4: AIG

An AIG document (`kind: "aig"`) is a **combinational** and-inverter graph with
optionally attached DFF boundary metadata. It contains no word cells, no mux
cells, and no DFF nodes in the graph itself; state is represented by cutting
register Q outputs as primary inputs and exposing D/reset/enable functions at
the boundary.

### 6.1 Graph representation

- Nodes are numbered `0 .. N-1`. **Node 0 is constant 0** and is not stored in
  the AND-node list. **Primary-input nodes** occupy `1 .. P` in the order of the
  `inputs` array. AND nodes occupy `P+1 .. N-1` and MUST be listed in strictly
  increasing node-ID order, with every fanin literal referencing a node ID
  strictly smaller than the AND node's ID.
- A **literal** is `(node: NodeId, neg: bool)`. Its value is the node's value
  XOR `neg`. The constants are literal `(0, false) = 0` and
  `(0, true) = 1`. Inversion exists only on edges; there is no complemented
  node kind.
- An AND node stores two literals `a` and `b`; its value is
  `value(a) & value(b)`. Its output is available as the positive literal
  `(id, false)`; consumers may negate it.
- Serialized literals use `{ "node": <id>, "neg": <bool> }` in this document's
  examples. Any compact in-memory encoding is allowed if semantics match.

```text
AigDocument {
  ir_version: "0.3",
  kind: "aig",
  inputs: [ AigInput { name: string, node: NodeId } ],     // nodes 1..P in order
  outputs: [ AigOutput { name: string, literal: Literal } ],
  and_nodes: [ AndNode { id: NodeId, a: Literal, b: Literal } ],
  dffs?: [ DffBoundary ]
}

DffBoundary {
  id: u32,
  q: NodeId,               // primary-input node representing Q
  d: Literal,              // combinational D function
  en?: Literal,            // active-high enable function
  rst?: Literal,           // reset function (async: direct PI node)
  clk_edge: "posedge" | "negedge",
  reset_kind: "none" | "sync" | "async",
  reset_active?: "high" | "low",
  reset_value?: 0 | 1
}
```

For a `none` reset, `rst`/`reset_active`/`reset_value` are absent. For a reset,
all three are present. `q` MUST be one of the primary-input nodes and each
primary-input node MUST be used by at most one `DffBoundary`. A `DffBoundary`
represents one bit-level DFF; word DFFs have already been split per bit. Clock
bits are metadata, not AIG inputs: clocks are not combinational data. Any
combinational logic feeding a DFF's `en` or synchronous `rst` appears as a
literal in the boundary; an asynchronous `rst` literal MUST be exactly a
positive primary-input literal driven by a module input port (no inversions or
logic beyond a library-level allowed polarity handling at the bit layer).

**Rust in-memory correspondence (M5.1).** The builder records the bit
design identity of each input as `AigSource::Port(BitId)` or
`AigSource::Q(CellId)`. The latter identifies the matching DFF. Its
clock source is retained as a bit ID in boundary metadata. The optional
reset record groups the literal, kind, polarity and value. These are
in-memory representations of the correspondence described above.
M7 changes the envelope version only for this layer.

The Rust lift flattens external data and output ports in declaration
order, LSB first, and appends Q inputs by ascending DFF ID. A clock pin
uses only metadata. If the same external bit separately drives data or
an output, that use retains an ordinary input literal. The source bit
interface supplies the port grouping and clock identities for comparison.

### 6.2 Canonical structural hashing

AIG construction is hash-consed. For every requested `and(lit_a, lit_b)` the
builder applies these rules in order:

1. If either literal is constant 0, return constant 0.
2. If one literal is constant 1, return the other literal.
3. If `lit_a == lit_b`, return `lit_a`.
4. If `lit_a == negate(lit_b)`, return constant 0.
5. Otherwise order the two literals canonically: compare `(node, neg)` with
   `false < true` and place the smaller first. Look up the ordered pair in the
   unique table; return the existing node's positive literal if present;
   otherwise allocate the next AND node ID and record it.

Structural hashing makes construction deterministic for a given sequence of
requests, but **does not make an AIG canonical for a Boolean function**:
different construction sequences or rewrites can yield different node tables
for functionally equivalent logic. Two AIGs are structurally equal when they
have the same number and order of primary inputs and, after canonical
construction/pruning, identical node tables, DFF boundary mappings, and output
literals. Functional equality requires SAT equivalence checking. Never assume
structural inequality implies functional inequality.

### 6.3 Lifting and invariants

Lifting from a bit-level netlist groups combinational cones and cuts every DFF:

- Primary inputs are module input data bits plus every DFF `q` bit. (Clock bits
  are not data inputs; reset inputs used by logic are ordinary primary inputs.)
- External output bits become AIG outputs. Every bit-level DFF becomes a
  `DffBoundary` with `d`, optional `en`, optional `rst`, edge/reset metadata,
  and `q` mapped to its primary-input node. These boundary literals are part of
  the equivalence correspondence even when they are not external outputs.
- Constants map to literals `0` and `1`; `buf`/`not`/gates are built with
  canonical `and` and literal inversion; `mux2(sel,t,f)` maps to
  `(sel & t) | (!sel & f)` built using AND nodes and complemented edges;
  DFFs are not inserted into the graph.

A valid AIG document satisfies all of the following:

1. `ir_version` and `kind` are correct; node 0 is constant 0; input node IDs are
   exactly `1..P` in array order; AND node IDs are exactly `P+1..N-1` in
   strictly increasing order; every fanin node ID is strictly less than the AND
   node ID; literals reference existing nodes.
2. No AND node violates canonicalization: no constant fanins, no identical
   fanins, no complementary fanins, both fanins ordered canonically, and no
   duplicate `(a,b)` node pairs. Every AND node is reachable from at least one
   output literal or DFF boundary literal (`reachable` includes DFF `d`, `en`,
   `rst`, and output literals); dead nodes MUST be pruned before serialization.
3. Every primary-input node is either a module data input or a DFF `q`; every
   primary-input node used as a DFF `q` has exactly one `DffBoundary`; boundary
   `q` nodes are distinct and valid; reset/enable fields are consistent with
   their `reset_kind` and presence rules.
4. AIG is purely combinational; there are no cell instances, no clock nodes, no
   latches, and no unmapped constructs. LEC of two AIGs with DFF boundaries
   MUST compare all external outputs and all boundary `d`/`en`/`rst` literals
   under matched primary inputs and state correspondence; unconstrained state
   is not proven equivalent merely because external outputs match for one
   trace.

---

## 7. Layer 5: Mapped netlist, technology library, and timing targets

A mapped document (`kind: "mapped_netlist"`) contains only instances of cells
from a validated technology library and explicit pin-to-bit connections. Area
and timing are library-derived; timing constraints are an optional attached
section.

### 7.1 Technology library model (`techlib`)

The library model is a separate schema produced by parsing a Liberty subset.
The [M6 reader](../../synth-rs/crates/techlib/README.md) documents the accepted
grammar, area-only cost and 12-input bound.
It is loaded alongside a mapped document for validation, LEC, emission, and
STA. Every model field used by mapping or timing MUST be validated; unsupported
Liberty attributes MUST be rejected or explicitly marked unsupported for the
requested analysis, never silently filled with zero.

```text
Library {
  name: string,
  revision?: string,
  cells: [CellModel]
}

CellModel {
  name: string,
  area: f64,                    // finite, >= 0
  pg_pins: [string],            // implicit power/ground, not logic nets
  input_pins: [string],         // order defines truth-table input indices
  output_pins: [OutputPinModel],
  ff?: FfModel,
  timing?: TimingModel          // absent for area-only cells, required for STA
}

OutputPinModel {
  name: string,
  function?: string             // truth table; required except on ff.state_pin
}

FfModel {
  state_pin: string,            // must be an output pin and the only state output
  clock_pin: string,
  clock_edge: "posedge" | "negedge",
  data_pin: string,
  enable?: { pin: string, active: "high" | "low" },
  reset?: { pin: string, kind: "async" | "sync", active: "high" | "low", value: 0 | 1 }
}
```

- **Truth tables.** For a combinational cell with `n = input_pins.length`
  logic inputs, each output pin MUST have a `function` string of exactly `2^n`
  characters `'0'`/`'1'`. For table index `i` in `0 .. 2^n-1`, bit `j` of `i`
  (LSB is `j=0`) is the value of `input_pins[j]`; the character at
  `function[i]` is the output value for that input combination. A zero-input
  cell has a one-character table; `"0"` and `"1"` cells are tie cells. Truth
  tables, not ad-hoc boolean-expression strings, are the normative model after
  parsing.
- **Sequential cells.** A cell with `ff` is a one-state-bit flip-flop:
  `state_pin` is the only state-holding output and MUST be an output pin with
  no `function` field (its value is modeled by `FfModel`, not as a
  combinational truth table); `clock_pin` and `data_pin` are input pins;
  optional enable/reset pins have the stated active level, kind, and reset
  value on the state output. An active asynchronous reset acts immediately. At the declared
  edge, active reset takes priority, an inactive enable holds state, and
  otherwise the FF loads `data_pin`. Cells with
  multiple independent state bits, both set and reset, or scan/test pins are
  outside the baseline model and MUST be rejected for mapping. Any additional
  output pin that is a pure combinational function of the logic inputs MUST
  have a normal truth table; an output derived from the internal state (for
  example an inverted state output) is not supported by the baseline model and
  MUST be rejected for mapping rather than approximated.
- **Pin legality.** Logic pins are exactly `input_pins` plus output pins;
  `pg_pins` are implicit power/ground and are not present in mapped pin
  connections. Duplicate pin names, an output function referencing missing
  inputs, invalid table lengths, unknown state/data/clock pins, negative or
  non-finite area, and malformed timing data are library errors (`E_LIB`).
- **Timing model.** M6 uses area plus an optional documented scalar cost for
  covering. M8 defines the normative timing subset: pin capacitance, cell delay
  arcs, setup/clock-to-Q (and hold/min-delay only if explicitly implemented),
  units, and how missing arcs are treated. A cell used by STA with an
  unsupported or missing required arc MUST cause an error, not a zero delay.

#### M8.1–2 · Normalized cell timing

```text
TimingModel {
  capacitance_pf: map<input_pin, f64>,
  edge_capacitance_pf: map<input_pin, [rise_pf, fall_pf]>,
  arcs: [TimingArc]
}
TimingArc {
  related_pin: string,
  pin: string,
  kind: Combinational | ClockToQ(edge) | Setup(edge),
  rise: Delay,
  fall: Delay,
  transitions?: [Delay, Delay],
  sense?: Positive | Negative | NonUnate,
  when?: string
}
Delay = Scalar(ns) | Load([(pF, ns)]) | Surface([ns], [pF], [[ns]])
```

The optional field above is a library model, external to the serialized
mapped design. IR 0.3 remains current. A library MUST either omit timing
for every cell or provide complete timing, including input capacitance for
every input pin. Each logic output requires one combinational arc from
each input that can change its truth table result. In explicit combinational
import mode a set of conditional arcs may replace that arc. The conditions
must partition the switching assignments of other inputs, with timing
sense verified under each condition. Analyze all compatible polarities
across the set. Constants require no arcs. The FF clock is the related
pin for both clock-to-Q and setup.
Require clock-to-Q on the state output and setup on data, enable and
synchronous reset, matching the clock edge. Async pins have capacitance
only. Reject extra and duplicate arcs.

All values MUST be finite. Only 2D propagation delays may be negative.
Setup uses scalar values. Each axis requires at least two strictly
increasing coordinates. Interpolate load curves linearly and surfaces
bilinearly. Reject extrapolation and missing required slews.
The [Liberty subset](../../synth-rs/crates/techlib/README.md#liberty-timing-subset)
normalizes capacitance to pF and time to ns.

### 7.2 Mapped document structure

```text
MappedDesign {
  ir_version: "0.3",
  kind: "mapped_netlist",
  library: string,                // must match the loaded Library name
  module: MappedModule,
  timing?: TimingConstraints
}

MappedModule {
  name: string,
  ports: [MappedPort],            // LSB-first bits, width >= 1
  bits: [Bit],                    // 1-bit nets, same shape as bit layer
  instances: [Instance]
}

MappedPort {
  name: string,
  direction: "input" | "output",
  bits: [BitId]                   // index 0 = LSB
}

Instance {
  id: InstanceId,
  cell: string,                   // must exist in the loaded Library
  pins: { [pin_name: string]: BitId },
  span?: SourceSpan,
  origin?: SourceSpan
}
```

- **One output driver.** A library output pin drives the bit connected to it.
  Every non-input-port bit (internal bit or output port bit) MUST have exactly
  one driving instance output pin. A top-level input port bit is driven
  externally and MUST NOT be connected to any instance output pin. Every
  instance input pin MUST connect to a driven non-floating bit. All output pins
  of an instantiated cell MUST be connected in the baseline (dangling outputs
  are `E_MAP`); every logic input pin of the cell MUST be connected.
- **No bare constants.** Constants are materialized as instances of library
  tie cells (cells whose truth table is constant 0/1). A design requiring a
  constant but carrying no legal tie cell fails with `E_MAP`. Do not invent a
  hidden `const0` instance outside the library.
- **Implicit power/ground.** `pg_pins` are not included in `pins` and are not
  bits in the module. Power intent, voltage domains, and supply nets are not
  modeled by this IR; a cell library that requires explicit power connections
  for a downstream flow needs a separate handoff step.
- **Retained state controls.** Mapped flip-flop instances MUST connect their
  clock, data, enable (if used), and reset (if used) pins explicitly. Each
  clock pin MUST connect directly to a top-level clock input bit (no
  combinational logic or data cell in between; clock-tree/CTS insertion is out
  of scope). Each asynchronous reset pin MUST connect directly to a top-level
  input bit; synchronous reset may be combinationally driven. The library cell's
  edge/reset/enable semantics MUST match the source DFF exactly. No clock gating
  is inferred unless a later explicit milestone enables it with a proven
  clock-gating cell model.
- **Ports and groups.** Mapped ports preserve top-level names, directions,
  widths, and LSB-first bit order. Port grouping belongs to the mapped module;
  instance pin connections are always individual bits.
- **Area.** The reported area is the sum of `area` over instantiated cells
  (derived, not an independent field). If an area annotation is stored in a
  debug document, the validator MUST recompute and compare it.

### 7.3 Timing constraints (minimal SDC subset)

The optional `timing` section is the parsed, normalized form of the approved
SDC subset. The baseline subset and units are:

```text
TimingConstraints {
  time_unit: "ns",
  capacitance_unit: "pF",
  clocks: [ { name: string, port: string, period: f64, waveform?: [f64, f64] } ],
  input_transitions?: [ { port: string, slew: f64 } ],
  input_delays: [ { port: string, clock: string, delay: f64 } ],
  output_delays: [ { port: string, clock: string, delay: f64 } ],
  loads: [ { port: string, capacitance: f64 } ]
}
```

- `create_clock`: `period > 0`; default waveform is `[0, period/2]` if omitted;
  if provided, two values with `0 <= rise < fall <= period`. The target is a
  top-level clock input port. Generated clocks, virtual clocks, and
  clock-group modifications are not in the baseline.
- `set_input_delay` / `set_output_delay`: target is a top-level data input or
  output port, associated with a declared clock name, delay finite and `>= 0`
  (baseline), optional min/max split is not in the baseline. If the same
  port/clock pair is specified more than once in an unsupported way, error.
- `set_input_transition` takes one finite nonnegative slew in ns per input port for both polarities.
- `set_load`: target is a top-level output port; capacitance finite `>= 0`.
- Unsupported SDC commands (`set_false_path`, `set_multicycle_path`, generated
  clocks, min/max exceptions, design-rule constraints, etc.) MUST produce
  `E_SDC`. Adding any of them requires a spec revision and timing semantics.
- Constraints MUST NOT alter connectivity or function. They are checked for
  legal references and used only for analysis; a netlist with an invalid
  constraint set must not be reported as passing timing.

#### M8.3–4 · Analysis binding and graph

The [Rust subset](../../synth-rs/crates/techlib/README.md#sdc-and-timing-graph)
normalizes one dedicated scalar input clock and maps keyed by whole
port name. The single clock reference and units are implicit in those
maps. Store constraints alongside the immutable mapped design. Each
output bit has a distinct external load, default zero pF. Missing input
and output delays MUST remain distinguishable from explicit zero.
Reject duplicate constraints, clock use as data, and any FF clock pin
outside the declared domain. Clock connectivity is checked at graph
construction against the actual library pin roles.

The pre-layout graph has one node per mapped bit under zero wire delay.
Sum all attached input pin capacitances and external loads before
evaluating each logic and clock-to-Q delay. Physical sinks count once
per pin regardless of Boolean support. Preserve parallel arcs when two
pins use the same net. A state output is a launch source. Setup checks
are endpoints on the nets driving the constrained inputs. Preserve each
FF edge. Only logic outputs participate in the combinational traversal
order. A constant has no incoming timing arcs.

### 7.4 Mapping contract and mapped invariants

Mapping takes a bit-level netlist (and its DFF boundaries) plus a validated
library. It computes k-feasible cuts, matches cut truth tables against cell
models (including pin binding and output inversion), and selects a cover under
the declared cost. Sequential boundary bits map to library flip-flops with
identical semantics; they are not covered by combinational cells.

A mapped result is valid only if:

1. `ir_version` and `kind` are correct; `library` names the validated library;
   all instance, bit, and port IDs are valid and unique; all cell names and pin
   names exist in the library.
2. Single-driver, input-port, load, and no-floating rules in section 7.2 hold;
   every DFF clock/reset/enable pin is explicitly connected with legal nets.
3. Every mapped combinational cone implements the corresponding input
   function: each cover cell's truth table equals the cut function under its
   pin binding; tie cells cover all constants; no unmapped logic remains.
4. Every mapped state element corresponds one-to-one to an input state element
   with identical clock edge, reset kind/active/value, and enable behavior (or
   a later documented sequential transformation with its own proof).
5. A SAT miter against the pre-map bit-level netlist, with library Boolean and
   FF models, reports UNSAT for all observable outputs and all boundary
   functions; any SAT or UNKNOWN result fails mapping. Icarus simulation with
   behavioral library models is also run, but does not replace the proof.
6. No output is emitted on validation, matching, coverage, library, or
   equivalence failure (`E_MAP`/`E_LIB`/`E_EQUIV`).

### 7.5 Pre-layout setup analysis

M8 uses one dedicated clock and analyzes maximum delay. Keep rising
and falling launch clock edges separate through all reconvergent logic.
Reference input and output delays to rising edges. Express all times
in ns relative to launch. A clock-to-Q delay seeds each FF source.
An explicit input delay seeds a data port. Ties have no switching
arrival. A missing input delay MUST mark affected endpoints as
unconstrained even when a parallel path has a known arrival.

For each launch edge propagate maximum predecessor arrival plus arc
delay. For combinational arcs with transition tables, propagate
arrivals and deadlines separately by signal polarity using the function's
unateness. Use maximum slew per polarity and directional pin loads where
available. Compute slack per polarity before taking the minimum. Arcs
without transition tables use the larger rise or fall delay.
Capture on the first strictly later active edge. Like or
coincident phases have one full period. With waveform [r, f] and
period T, distinct rising-to-falling edges have f − r, and falling-to-rising
edges have T − f + r. Subtract setup or output delay to obtain each
deadline. In reverse combinational order propagate minimum successor
deadline minus arc delay. Slack is required time minus arrival. Preserve
each capture deadline for endpoint reports even where a tighter fanout
controls the net. Nonfinite arithmetic fails with `E_TIMING`.

Report the worst path per endpoint and launch phase, sorted by slack.
A known negative slack yields `VIOLATED`. Otherwise missing constraints
on switching paths or no timed checks yield `INCOMPLETE`. Only remaining
cases yield `MET`. The verdict applies to this pre-layout model only.
Wire delay, wire capacitance, skew and uncertainty are zero. No
hold, recovery, removal, extraction or signoff is modeled.

Remapping under constraints MUST repeat the SAT checks of §7.4 and
rebuild timing under unchanged constraints before publishing. Reject
incomplete coverage for automatic selection. Trial errors MUST preserve
the active design and constraints.

---

## 8. Lowering, pass, equivalence, and serialization contracts

### 8.1 Lowering contracts between layers

Each lowering has a precise input layer, output layer, and preservation claim.
The preservation claim is not "the tests pass"; it is the relation the tests
and proofs instantiate.

| Lowering | Preserves | State/clock/reset obligation | Required evidence |
| --- | --- | --- | --- |
| AST -> word (`elaborate`) | Elaborated two-state behavior of the approved SV subset for the selected top | Every source state variable becomes a `dff` with exact edge/reset/enable; hierarchy flattened; widths/signedness explicit | Word validator; Icarus differential simulation against source; negative tests. Formal miter cannot directly consume arbitrary SV, so SAT against the AST is out of scope unless a separate trusted front end is added. |
| Frontend -> Typed RTL (native R5, slang R9) | Selected, specialized behavior with explicit conversions and ordered processes | Keep events, initialization obligations and hierarchy | Section 3.7 validation and producer fixtures in section 3.9 |
| Typed RTL -> word (`rtl-lower`) | Same settled outputs and effective updates for supported inputs and state | Infer controls and memory, preserve startup assumptions and flatten connectivity | Word validator, section 3.9 comparisons and applicable sections 4.1 and 9.12 proofs |
| Word -> bit (`bit-blast`) | Same combinational function on every signal bit; same state transition relation | Each word DFF becomes per-bit DFFs with identical shared controls and per-bit reset bits; Q/D bit correspondence explicit | Bit validator; differential simulation; from M4, SAT on combinational cones with DFF Q mapped as inputs and D/en/rst boundary outputs matched |
| Bit -> AIG (`aig`) | Same combinational functions and same DFF boundary relation | Q bits become primary inputs; D/en/rst functions become boundary literals; state metadata copied unchanged | AIG validator; SAT equivalence against bit-level cones and boundary functions |
| AIG -> mapped (`techmap`) | Same Boolean functions and same state transition relation | Every DFF maps to a library FF with identical semantics; no state is added, removed, or merged | Library/model validation; mapped validator; SAT equivalence with library models; Icarus simulation with behavioral cell models |
| Mapped -> Verilog (`emit`) | Exact structural connectivity, names, constants via tie cells, and timing constraints in output | Clock/reset/enable pins and parameters emitted exactly; no optimization or inference | Emitter golden tests; Icarus simulation of emitted netlist with cell models; re-parse/compare where supported. Emission itself must not transform logic. |

Notes:

- **Constant folding during elaboration** is allowed when it is part of
  evaluating parameters, generate conditions, or constant expressions; it must
  agree with the language's two-state semantics. No Boolean optimization pass
  may be hidden in `elaborate` beyond what the subset explicitly needs.
- **Width and signedness conversion** is explicit: the lowerer inserts `extend`,
  `slice`, or `copy` cells; later layers never guess. When lowering to bits,
  signedness no longer exists as a wire attribute; its effect is already
  encoded in the gate network.
- **Hierarchy flattening** must preserve port direction and all connections.
  Flattened display names must not collide; if a name is escaped or generated,
  connectivity still uses IDs.
- **Unsupported at a boundary** is a hard error. Lowering must not drop state,
  approximate an opcode, turn an async reset into a sync one, or tie an unknown
  input to a constant.

### 8.2 Pass contract

Every pass in `passes` (and every equivalent transform elsewhere) MUST obey:

1. **Typed and pure.** It takes an immutable input document plus explicit
   options and returns a new document plus structured stats. It performs no
   file I/O, no global-state mutation, and no hidden dependency on wall-clock
   time or hash iteration order for semantics.
2. **Validate before and after.** It validates the input layer and the output
   layer. If the input is invalid, the pass fails; it does not "repair" invalid
   input silently. The output must pass the layer validator before it is
   returned.
3. **Preserve semantics as stated.** Every functional transform MUST run the
   applicable equivalence obligation (section 8.3) and MUST fail closed on
   `Different`, `Unknown`, timeout, or checker error. It MUST NOT emit or return
   an unproved transformed netlist as success. Before M4 exists, only
   invariant checks and differential simulation are available; reports MUST
   state that limitation rather than imply proof.
4. **Stats and reproducibility.** Each pass reports input/output counts (cells,
   bits/nodes, area estimate, depth/level where relevant), options, and the
   proof result. Output ordering and generated IDs/names SHOULD be
   deterministic for identical input and options.
5. **Source provenance.** Passes SHOULD preserve or compose `span`/`origin`
   information on rewritten objects, or at least attach the originating span of
   the rewritten cone. Dead objects may drop spans with the object.
6. **No idempotence or monotonicity promise.** Running a pass twice may change
   counts or prove nothing new; a rewrite may increase area locally while
   reducing delay or enabling later wins. Do not assert idempotence or
   monotonic improvement in a contract unless a specific pass defines it.
7. **Failure is atomic.** A failed transform leaves no partial result in the
   session, and the CLI does not write a transformed output file for the failed
   step.
8. **No silent weakening.** Passes MUST NOT delete tests, waive layer checks, or
   skip an equivalence obligation for a "known safe" case; special cases need a
   proved lemma or a documented, reviewed exception.

### 8.3 Equivalence obligations and result meanings

For two netlists with matched primary inputs and matched observable outputs,
the combinational miter is:

```text
differ = OR over outputs (output_ref XOR output_impl)
```

The miter is encoded to CNF via Tseitin clauses; a SAT solver returns:

- **UNSAT -> Equivalent.** No input assignment makes any matched output
  differ, within the encoded model.
- **SAT -> Different.** The satisfying assignment is a counterexample; it MUST
  be replayable on both circuits and must actually produce a difference.
- **UNKNOWN / timeout / solver error -> Error.** Never treat as equivalent.

For a bit-or-word netlist with DFFs, combinational LEC compares external
outputs and all DFF boundary functions (`d`, and `en`/`rst` where present)
under matched data-input primary inputs and matched state correspondence
(each reference Q to its implementation Q). This proves one-step transition
equivalence under the state mapping, not arbitrary sequential equivalence and
not equal reset behavior unless reset values/polarity are checked separately.
Sequential transformations such as FSM re-encoding or retiming need a separate
sequential proof with an explicit reset assumption, invariant, bound, or
induction argument; bounded depth MUST be reported.

For feedback normalization compare effective loads (enable selects D
or Q), retaining the reset function, reset metadata and clock checks.
For one-hot recoding, the reset values MUST satisfy hot = 1 << binary.
Prove equality of all outputs and preservation of that relation for all
binary codes and inputs, including subsequent resets. This induction
applies from the common synchronous reset edge. Pre-reset equality is
unspecified. Zero-hot and multi-hot vectors decode to binary zero.

Additional rules:

- Output matching and input matching MUST be explicit and total for the
  compared scope. Missing or extra observable outputs are a mismatch, not
  ignored.
- Counterexample replay uses the IR evaluator or simulation; a witness that
  cannot be replayed is a checker error and fails closed.
- SAT solver resource limits are reported. A proof is only for the encoded
  combinational/one-step boundary; it cannot establish timing, power, or
  physical correctness.
- From M4 onward every pass and lowering that changes logic or state MUST be
  gated by its applicable equivalence check. Technology mapping additionally
  uses the validated library cell models.

#### R41 partitioned word-to-bit equivalence

For bitblast candidates the checker may discharge the full set of
§8.1 observable equalities by induction over the validated combinational
word order. Match the entire port, signal and DFF boundary before the
first query. Only matched input and arbitrary Q pairs start as equal.

1. Compare the independent symbolic result and actual candidate cone for
   every bit of the current word cell. Stop at matched sources and earlier
   proved pairs. Each distinct reference cut bit is a free variable shared
   with all its proven aliases. Keep known reference constants fixed.
2. Within the query, a buffer denotes its input. Identical gate kinds and
   ordered translated operands denote the same Boolean term and may share
   one Tseitin definition. Compare every result with XOR and assert the OR
   of the differences. Require UNSAT before adding any result to the cut.
   A per-run cache may reuse UNSAT only on equality of the complete CNF,
   including variable count, clauses and asserted disagreement.
3. Check all original observable pairs against the final correspondence.
   A local SAT assignment can violate correlations among cut inputs.
   On local SAT or an unresolved final pair, use the complete original
   miter with the remaining budget. Only a replayed full-boundary witness
   establishes a difference. Unknown or checker error blocks publication.

Charge every solver call to the original decision, conflict and learned
literal limits. Report the original source and observable counts, local
partitions and reuse, and summed CNF sizes and work over actual searches.
The default implementation partitions candidates with at least 65,536
bit wires. R83 also partitions smaller candidates when a mux selector
depends combinationally on an ordering comparison (`<`, `<=`, `>`, `>=`).
Trace selector inputs back to primary inputs and register outputs.
Memory contracts and explicit selector cofactors retain their
specialized whole-design checks.

#### R42 partitioned bit-to-AIG equivalence

At 65,536 bit wires or more, the lift may retain a temporary literal for
each data bit, the original AND definitions and the compaction map.
An explicit equivalence check may reconstruct this record. Both checks
must verify the graph supplied for comparison.

1. Validate the ordinary one-step boundary, including clock identity and
   register metadata. Match each data input and arbitrary Q to its positive
   source. Clock-only ports require no data literal. Match all output
   positions and D, enable and reset pins with their projected literals.
2. Require an acyclic construction graph. Constant zero and the inputs
   retain their IDs. The surviving ANDs must reproduce the entire compacted
   graph in order, with both mapped fanins and their phases intact.
3. For each combinational bit cell in order, compare its Boolean operation
   on matched operands with its recorded literal. Expand up to two AND
   levels, normally stopping at operands. R51 preserves a shared child
   AND definition when that child is also an operand and both its fanins
   are operands. For example, a mux can share its true product `s & t`
   with its false input. Reuse the actual AND and its edge phases on
   both sides of the comparison. Acyclicity and the preceding cell proofs
   establish this relation without constraining any independent input.
   Each free node has one independent value shared across both expressions. Preserve constant zero and apply each
   edge complement. UNSAT proves the result for every possible cut value,
   including all assignments realizable in the construction graph.
4. Use the R41 cache and cumulative budget rules. If correspondence fails
   or a local query returns SAT, require the full boundary check with the
   remaining budget. Replay any full witness on the supplied AIG. A limit
   or error leaves the candidate unpublished.

#### R43 verified miter reduction

For graph-to-graph and bit-to-mapped comparisons with at least 65,536
combined bit wires, the checker may reduce the complete disagreement
circuit before solving it. Match the original one-step boundary first.
For mapped designs reconstruct logic from the finished instance pins
and Liberty models independently of cut selections.

1. Build the ordinary XOR/OR miter over the matched primary inputs and
   arbitrary register outputs. Apply R42 to prove a shared AIG for this
   single-output circuit. Reconstruct its explicit AND and NOT operations.
2. Lift this circuit again. Where both operands of an AND are functions
   of the same two nodes, propose a canonical representation from their
   four-row truth tables. The proposed result may be a constant, a literal,
   a minterm, parity or a complement. Prove each result using the R42
   local miter, expanding up to two levels on the operand side as well.
   Keep all remaining cut values independent. The truth tables alone
   cannot discharge a proof obligation.
3. Assert disagreement on the reduced circuit, even for a constant output.
   Only UNSAT establishes equivalence. Replay SAT assignments in original
   source order on both original operands and through the direct graph or
   mapped simulator. A failed replay is a checker error.

Within each comparison, both lifts, fallback queries and the residual
search share one cumulative SAT budget. Report the original boundary
counts and sum all partition counts, cache hits and solver work. Resource
exhaustion blocks publication. The cover and assembled design continue
to require separate proofs.

### 8.4 Serialization guidance

**JSON debug documents.** JSON is for debugging, review, and test fixtures; it
is not a performance format and is not a simulation netlist. Requirements:

- Include the common envelope from section 2.6, emit arrays in deterministic
  order, and use the exact field names and cell opcodes defined above. Do not
  serialize Rust internal layout or hash-map order.
- Numbers used for widths, IDs, and bit positions are integers; constant bits
  are the exact MSB-first string of `'0'`/`'1'` of length `width`; no implicit
  zero/sign extension occurs on load. A reader MUST reject a width mismatch or
  invalid bit character.
- Unknown fields, versions, kinds, opcodes, and enum spellings MUST be rejected.
  Optional fields not relevant to a layer MUST either be absent or validated
  according to that layer's schema; they must not change semantics.

Word-level example for the `and_gate` smoke design:

```json
{
  "ir_version": "0.3",
  "kind": "word_netlist",
  "module": {
    "name": "and_gate",
    "ports": [
      { "name": "a", "direction": "input",  "signal": 0 },
      { "name": "b", "direction": "input",  "signal": 1 },
      { "name": "y", "direction": "output", "signal": 2 }
    ],
    "signals": [
      { "id": 0, "name": "a", "width": 1, "signed": false },
      { "id": 1, "name": "b", "width": 1, "signed": false },
      { "id": 2, "name": "y", "width": 1, "signed": false }
    ],
    "cells": [
      { "id": 0, "kind": "binary", "op": "and", "a": 0, "b": 1, "y": 2 }
    ]
  }
}
```

Corresponding AIG example (inputs at nodes 1 and 2, AND at node 3):

```json
{
  "ir_version": "0.3",
  "kind": "aig",
  "inputs": [
    { "name": "a", "node": 1 },
    { "name": "b", "node": 2 }
  ],
  "outputs": [
    { "name": "y", "literal": { "node": 3, "neg": false } }
  ],
  "and_nodes": [
    { "id": 3, "a": { "node": 1, "neg": false }, "b": { "node": 2, "neg": false } }
  ]
}
```

**Mapped Verilog output.** Emitted netlists for simulation/implementation are
structural: module ports, net declarations, and named library-cell instances
with named pin connections plus tie-cell instances for constants. They MUST NOT
contain behavioral `always`, delays, initial blocks, or synthesis pragmas that
change semantics. Use deterministic naming, escape or avoid identifier
collisions, and explicitly connect clock/reset/enable pins on sequential cells.
Preserve port width and LSB-first bit order. Do not emit a partial module on
error.

**BLIF (if emitted).** BLIF is an optional AIG/logic exchange format for tools
such as ABC. Its `.inputs`, `.outputs`, `.names`, and sequential directives must
be generated from the validated layer semantics without silently dropping
reset/clock metadata; if the target format cannot express a sequential feature,
error rather than lose it.

**Debug word-level Verilog.** Before mapped emission exists, a clearly labeled
debug emission of word-level IR (for example `assign`/`always_ff` forms) may be
used for M2 differential simulation. It must preserve reset/clock semantics
exactly and must not be presented as a standard-cell mapped netlist.

**Debug bit-level Verilog.** M3 may emit validated bit IR for differential
simulation with the label `// synth-rs: bit-level simulation netlist (unmapped)`.
Use one-bit continuous assignments and nonblocking clocked processes with
the semantics of §2.4. Preserve public port order, direction and width.
Bit position zero corresponds to the LSB. Multiple output positions may
consume the same driver, including a primary input. No initial state is added.

---

## 9. M0 implementation state and roadmap

### 9.1 What M0 actually implements

M0 is a **harness skeleton**, not a synthesizer. The required behavior is:

| Invocation | Required behavior |
| --- | --- |
| `synth-rs -h` | Print usage to stdout, exit 0 |
| `synth-rs --version` | Print the Cargo package version to stdout, exit 0 |
| `synth-rs -p "<script>"` | Execute the script statement by statement; exit 0 only if every statement succeeds |
| `read_verilog <path>` | Read the whole source file as bytes into the session; no parsing or validation |
| `synth` | No-op synthesis step; requires a loaded source; records that synthesis ran |
| `stat` | Requires a loaded source; print a minimal non-normative summary (at least source path and byte count) and exit successfully |
| `write_verilog <path>` | Requires a loaded, synthesized single source; write the exact bytes read, byte-for-byte, to `<path>` |
| Unknown flag, unknown verb, wrong arity, malformed/empty script | Diagnostic on stderr, nonzero exit, no output file written |

M0 script syntax and session rules (deliberately minimal):

- Statements are separated by `;`. Leading/trailing whitespace and empty
  statements (for example a trailing `;`) are ignored. A script containing no
  nonempty statement is an `E_CLI` error. Splitting is on ASCII
  whitespace; quoting, escapes, comments, and variable expansion are not
  supported at M0. A path containing whitespace cannot be expressed.
- Verbs and paths are case-sensitive. Paths are interpreted relative to the
  process current directory. Exactly one `read_verilog` is allowed per session;
  a second is an error. `synth` and `stat` may be repeated once a source is
  loaded. `write_verilog` requires that `synth` has succeeded in the session.
- `write_verilog` is a **byte-exact identity passthrough**: no newline is added
  or removed and no formatting is changed. It must not create parent
  directories. On any failure, including an unwritable path, it must not leave
  a partial/new target file behind. On success it may overwrite the target.
- Execution stops at the first failing statement. Errors go to stderr with a
  nonzero exit; a failed session must not be reported as success. Script,
  session-order, and argument failures use `E_CLI`; file read/write failures
  use `E_IO`.
- M0 does not parse SystemVerilog, build any IR layer, optimize, map, or check
  equivalence. The M0 `write_verilog` exception exists only to prove CLI,
  files, and harness plumbing; it MUST be replaced by real lowering/emission as
  soon as the relevant milestone exists, and MUST NOT be described as synthesis.

The harness `synth-rs/scripts/diff_test.sh` at M0 MUST:

1. run the canonical flow on `examples/and_gate.sv`, writing under `build/`;
2. compare the output byte-for-byte with the input and fail on any difference;
3. compile and simulate the example/testbench with Icarus and fail unless the
   self-checking testbench prints PASS;
4. exit nonzero on any failure and print enough context (command, exit code,
   first difference) to diagnose it.

M0 has no SAT equivalence evidence. Reports MUST say that byte identity and
simulation are the only M0 evidence.

### 9.2 Explicitly unimplemented at M0

The following are **not** present in M0 and MUST return explicit errors or not
be exposed at all; they must not fake success:

- lexer/parser/AST construction and SystemVerilog diagnostics;
- parameter/generate evaluation, expression typing, process lowering, hierarchy
  flattening, or any word-level netlist;
- bit-blasting, constant propagation, DCE, structural hashing, AIGs, rewriting,
  SAT sweeping, technology mapping, FSM/memory transforms;
- Liberty or SDC parsing, delay models, static timing, area reports;
- real Verilog/JSON/BLIF emission of a transformed netlist;
- miter/CNF/SAT equivalence checking;
- any CLI verb or option other than the M0 set above. Future verbs/flags for
  LEC, mapping, constraints, or reporting are defined by their milestone
  briefs and a revision of this document; M0 must reject them rather than
  guessing.

IR type definitions and validators MAY exist in the M0 skeleton as planned
contract scaffolding, but only the M0 CLI path in section 9.1 is required to
work. A skeleton validator that is not wired to any accepted flow is not
evidence for a later layer.

### 9.3 Layer/milestone roadmap

| Milestone | IR or capability added | End-state evidence expected |
| --- | --- | --- |
| M0 | CLI skeleton, harness, identity passthrough, IR contract | Build/tests, help/version, byte diff, Icarus example PASS; no formal proof claimed |
| M1 | AST (`sv-frontend`) with spans and unsupported-syntax rejection | Positive/negative parser corpus, Icarus syntax cross-check |
| M2 | Word-level netlist (`elaborate`) | Word validator; Icarus differential simulation vs source; negative structural tests |
| M3 | Bit-level netlist and `const_prop`/`dce`/`hashing` | Bit validator; exhaustive/random simulation; pass stats; no SAT yet |
| M4 | Miter + CNF + SAT equivalence in `passes::equiv` | UNSAT claims, SAT witnesses replayed, pass gating active |
| M5 | AIG + `aig`/sweep passes | Canonical AIG tests; per-pass SAT proofs; node/depth stats |
| M6 | `techlib` Liberty subset + mapped netlist + `techmap` | Cell model checks, mapped validator, proof with library models, mapped Verilog simulation |
| M7 | Sequential normalization, FSM, memory lowering (schema additions bump version as needed) | Sequential trace tests, bounded/inductive proofs with stated assumptions, exact memory semantics |
| M8 | Timing/area model and minimal SDC constraints | Hand-checked STA/slack, area sums, constraint validation, pre-layout limits documented |
| M9 | Tape-out boundary documentation and handoff checks | Capability matrix, evidence index, external LEC instructions/results or explicit gaps |

Any schema extension introduced at M7 or later that changes cell kinds,
required fields, or accepted constructs MUST follow section 1.3 and update this
specification with tests.

### 9.4 M2 simulation flow

M2 retires the M0 passthrough described in section 9.1. The command
`synth [-top <name>]` parses the loaded source, elaborates one top and
validates the flat word netlist. Multiple modules require explicit top
selection. After synthesis, `stat` includes word-level counts.
`write_verilog` emits the labeled simulation form from section 8.4 and
retains the M0 file failure guarantees. The harness runs the same
self-checking bench on source and emitted designs and compares their logs.
Formal equivalence is deferred to M4.

### 9.5 M3 simulation flow

`bitblast` derives a fresh bit design from the last successful `synth`.
`const_prop`, `dce` and `hashing` require a bit design and update it only
on success. `stat` includes the lowering and subsequent pass history.
`write_verilog` selects the active bit design when present and keeps the
file guarantees of §9.4. A new successful `synth` returns to word mode.

### 9.6 M4 verification flow

Each bit command in §9.5 requires UNSAT under §§8.1–8.3 before publishing
its result. `stat` reports the proof and search counts for each stage.
`equiv` checks the active design against the latest successful bitblast,
reports the result and leaves history unchanged. It requires a bit design.
`sat_limits <decisions> <conflicts> <learned_literals>` sets nonnegative
per-query budgets for subsequent checks. Defaults are 1000000, 100000
and 4000000 respectively. A failed query stops the script before later
writes. Earlier successful writes remain in place.

### 9.7 M5 AIG flow

`aig` requires a successful `bitblast` and starts a graph from the current
bit result. Repeating `aig` resets graph history. `balance`, `rewrite`
and `sweep` require an active graph. These four commands take no arguments
and publish results only after UNSAT. Local rewrite and sweep checks
supplement the whole-graph checks. `cuts [k]` analyzes the graph without
changing it. The bound ranges from one to four with default four.

The CLI retains the bit layout to supply port grouping and clock identity.
`stat` includes AIG input, output, register, AND, literal and depth counts
and proof statistics. `equiv` compares the active graph directly to the
original bitblast result under the matched DFF boundary. `write_verilog`
renders the active graph as unmapped simulation Verilog using the file
guarantees of §9.4. Bit optimizations in graph mode are errors. A new
`bitblast` returns to bit mode and `synth` returns to word mode.

### 9.8 M6 mapped flow

`read_liberty [-comb] <file>` validates one technology library (§7.1).
The optional [combinational mode](../../synth-rs/crates/techlib/README.md#mixed-library-import)
reports excluded cells and validates the retained set. The loaded
library survives design restarts.
`techmap [k] [-sdc FILE [-max-area A] [-recover-area] [-jobs N] [-memory-mib N]]` requires a library
and the retained AIG. It selects a cover with 1–4 leaves per cut (default 4),
restores the bit interface, and binds each register by its source DFF ID.
With `-sdc`, rematch critical cuts under the same constraints, keep
the best worst setup slack with lower area as a tie breaker, and reject
incomplete coverage or a final area above the optional inclusive limit.
The optional positive integer job and memory limits bound independent local
trials on one immutable cover. Default to one worker. Memory in MiB controls
admission by estimate. Preserve candidate order, trial limits and tie breaking.
Rebuild timing for potential winners and discard the round's scores after
each accepted change. Automatic architecture trials run inner searches inline.

The optional CLI flag `--cover-cache DIR` permits explicit `techmap` to
reuse initial gate choices. Scope entries to the executable and schema,
command history, consumed source and include buffers, frontend options,
library, storage, constraints, physical AIG, mapping goal and proof limits.
Resolve every choice against fresh candidates. Require unique producers,
ordered dependencies, full root coverage and no unused gates. Invalid
entries fall back to selection. Publish entries atomically after successful
mapping checks. Timing recovery, proofs and export still run normally.
See [R74](../../synth-rs/benchmarks/r74/README.md) for limits and tests.
Optional area recovery follows timing rematching. Each recovery move
must reduce total mapped area without losing checks, creating a new
setup violation or worsening any existing violation. Compare checks
individually by endpoint and clock phases. The default area objective
of `synth_auto -sdc` also applies recovery before comparing architectures.
An explicit timing query may report negative slack. Automatic selection
requires nonnegative worst slack. Repeated mapping starts from the
retained graph. Only successful structural
validation and UNSAT results for the cover and mapped design publish a result.
`stat` includes library, area, counts, pruning and both proof reports.
`equiv` checks the mapped design against the original bitblast.

In mapped mode `write_verilog` uses §8.4 structural output and §9.4 file
guarantees. Each output load connects to a driver net. Direct wire aliases
implement shared output positions and input passthroughs. They contain no
logic or constants. A new `aig`, `bitblast` or `synth` exits mapped mode.
Replacing the library or running earlier-stage optimizations while mapped
is a command error.

---

### 9.9 M7 sequential flow

In bit mode, `normalize_ff` extracts enables and `fsm` reports a candidate.
`onehot [depth]` requires induction and a bounded reset trace before
publication. `seqcheck [depth] [reset|arbitrary]` compares primary outputs
before and after each of 1–256 edges (default 16). Inputs are shared
and stable across an edge. Require a dedicated common clock with one
edge and synchronous logic. Start with matched arbitrary Q by DFF ID
or immediately after common synchronous reset. Later inputs are free.
After a sequential change, `equiv` rechecks the relation from bitblast
and checks the active implementation against the retained state boundary.
See [M7](M7.md) for the frontend subset, limits and evidence.

### 9.10 M8 timing flow

After `techmap`, `report_area` works on either library kind.
`read_sdc <file>` binds a timed library mapping. `report_timing [n]`
reports the worst n checks (default five). `optimize_timing` compares
the incumbent and k=2–4 covers by maximum worst slack then minimum area.
The CLI preserves normalized constraints as `// SDC ` comments on mapped
Verilog output. The [M8 notes](M8.md) record commands and evidence.

### 9.11 M9 handoff evidence

The [handoff review](M9.md) records independent checks on two exported
designs. These checks use the reference source and emitted Verilog with
functional cell models. They supplement the section 8 proof obligations
for the named examples only. The [production gap register](m9/production-gaps.md)
lists outstanding external checks. M9 adds no serialized fields or CLI
commands.

### 9.12 M14 reset-qualified synthesis

`synth -top NAME -assume-reset PORT high|low` requires the specified
one-bit unsigned input at the named level on the first rising edge of
the single dedicated clock. This option applies to initialized designs
with synchronous reset. Before publishing the candidate, prove that
independent arbitrary register values produce related states at that
edge, equal settled outputs in all related states under shared inputs,
and related successors for all shared inputs including later resets.
See [M14](M14.md) for the supported relations. Preserve the assumption
and proof result in the session and Verilog comments. The hardware IR
continues to have unspecified power-up state. No implicit initialization
is added. Missing qualification or an inconclusive proof blocks emission.

Qualified bit lowering MAY implement synchronous reset and enable on
the data path before ordinary mapping. Require a separate proof comparing
all outputs and effective next bits with arbitrary matched state and
inputs, matching the clock, edge and register identities. Preserve all
external ports. Asynchronous controls cannot use this transformation.
The resulting proved bit boundary is the basis of later comparisons.

## 10. Assumptions and conformance checklist

### 10.1 Draft assumptions

The following are labeled **[ASSUMPTION]** because they are design choices in
this draft, not requirements supplied from outside:

1. **Two-state-only IR.** `X`/`Z` and don't-care optimization are rejected
   rather than assigned semantics (section 2.2).
2. **Source location columns are byte columns**; byte offsets are authoritative
   (section 2.1).
3. **Word-level single driver is bus-granular**, while bit-level single driver
   is per-bit; partial word drivers lower through the bit layer (section 4.1).
4. **Async reset is constrained to a direct top-level input**, while sync reset
   may be combinational; multiple independent clocks are representable in the
   IR, but CDC checking/synchronization is out of scope (section 2.4).
5. **Word cell opcodes, field names, and typing rules** (including unsigned
   slices/concats, equal-width arithmetic operands, and same-signedness compare
   operands) are this draft's chosen IR contract (sections 2.5 and 4.2).
6. **Memory opcodes remain reserved under `0.3`**. Section 4.1 specifies
   the optional word memory contract introduced in 0.2 and extended in 0.3.
7. **AIG structural equality is not functional equality**; functional claims
   require SAT. DFF boundaries are matched by a state mapping, and one-step
   combinational LEC is not a full sequential proof (sections 6 and 8.3).
8. **Library truth tables use the first input as the LSB of the table index**,
   and the baseline FF model is single-state-bit without scan pins; other
   library constructs are rejected or deferred (section 7.1).
9. **The M8 timing/constraint subset** (ns/pF, create_clock, input/output delay,
   set_load, no generated clocks/exceptions) and pre-layout wire-delay
   assumptions are the baseline; additions need a spec revision (section 7.3).
10. **M0 CLI details** (semicolon/whitespace script splitting, one source,
    `synth` required before `write_verilog`, non-normative `stat` text,
    byte-exact passthrough) are minimal harness choices (section 9.1).
11. **SAT/mapping support remains inside `passes`** unless an explicit
    architecture decision adds a crate (see CURRICULUM.md).

### 10.2 Conformance checklist

Before claiming an implementation conforms to this specification:

- [ ] For a Typed RTL path, the producer and shared lowerer satisfy sections
      3.3–3.9, including independent source simulation and state correspondence.
- [ ] The serialized layer document has the correct `ir_version` and `kind`; unknown
      fields/kinds/versions are rejected.
- [ ] Every required ID reference resolves; IDs are unique in their namespace;
      widths and constant bit strings are exact (`W >= 1`).
- [ ] Layer invariants pass: single driver, no undriven/floating loads, legal
      clocks/resets/enables, no latches/tri-states/unsupported opcodes, and
      combinational acyclicity with DFF edges cut.
- [ ] Lowerings performed only the transforms allowed at that stage; widths,
      signedness, state controls, and hierarchy were handled explicitly.
- [ ] Every functional pass validated input/output and ran its required
      equivalence check; `Different`, `Unknown`, timeout, and checker errors
      failed closed with no emitted output.
- [ ] Sequential/FSM/memory claims state their reset assumption, bound, and
      correspondence; no bounded result is described as unbounded proof.
- [ ] Mapped netlists validate against the actual loaded library, use no bare
      constants, retain clock/reset pins, and were proved against their input.
- [ ] JSON/Verilog/BLIF serialization is deterministic where required and never
      drops or alters semantics; M0 passthrough is labeled as such.
- [ ] Tests include both positive and negative cases, Icarus differential
      evidence, and SAT equivalence where applicable; no test or warning was
      weakened to obtain a pass.
- [ ] The report lists changed files, assumptions, exact commands run, and
      quoted results, and clearly states what was not implemented or not proven.


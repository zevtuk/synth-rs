# Native elaboration

## R5 native Typed RTL producer

Use [`typed_rtl`](src/typed/mod.rs) to inspect a selected design before
hardware inference. From the Cargo workspace, run the example on one or
more source files. The top name comes first.

```sh
cargo run --locked -q -p elaborate --example typed_rtl -- accumulator benchmarks/r0/accumulator.sv
cargo run --locked -q -p elaborate --example typed_rtl -- bank crates/elaborate/tests/fixtures/bank.sv
cargo test --locked -p elaborate --test typed
```

The [example](examples/typed_rtl.rs) registers each source using the same
path and text supplied to `sv_frontend::parse_file`. Pass the combined AST,
selected top and `&[(&str, &str)]` path/text pairs to `elaborate::typed_rtl`.
The producer uses the text to register byte locations and distinguish
edge-triggered `always` from `always_ff`, which share a native AST variant.
The returned [`rtl_ir::Design`](../rtl-ir/README.md) owns its records.
Drop the sources and AST, then call `finish()` to validate and freeze the
result. The dump requires no live frontend state.

The producer shares scope resolution, constant evaluation, expression
sizing and loop stepping with direct elaboration. It preserves hierarchy,
qualifies generated declarations with iteration paths and keeps procedural
updates in execution order. It preserves unpacked array indices and bounds
until memory or split-wire lowering. Indices must satisfy the R2 bounds
checks. R77 accepts bounded procedural packed writes, including nested
concatenations. Continuous targets still require static packed offsets. The same 32-level
hierarchy limit and 16,384 expansion budget cover the selected design.

### R0 comparison

The [R5 tests](tests/typed.rs) rebuild all eight positive designs twice,
check deterministic dumps after dropping the frontend, and compare every
top port's name, direction, width and sign with direct word elaboration.
They also check expected continuous driver, process and procedural write
counts, including expanded instances and loop iterations.

The native accumulator dump allocates IDs in source traversal order. It
retains a type record per origin and distinct targets for the reset and
load assignments. Both target the same register. Both eight-bit operands
extend to nine bits before the addition, as in the hand-built R4 fixture.
Mixed expressions can require an explicit reinterpretation before unsigned
extension. Port output conversions follow the child type before applying
the parent's destination sign.

| R0 negatives | R5 result |
| --- | --- |
| `unknown`, `unsupported`, `bad_index`, `missing_child`, `blocking_state` | Parser or producer rejects with the same error class as the direct path. |
| `latch`, `drivers`, `undriven`, `cycle` | Structurally representable. R6 checks coverage, conflicting or absent drivers and hardware cycles. |
| `unqualified`, `unsafe_start` | Preserve initializers and events. R7 enforces the M14 reset assumption and proof before publishing hardware. |

R5 does not emit a word netlist or establish behavioral equivalence.
The [CLI](../../README.md#selecting-a-frontend) uses direct elaboration by default and selects Typed RTL with `synth -frontend native`. [R8](../../../docs/synth-rs/TypedRTL.md) compares direct and shared hardware.

## Word-level elaboration (M2.3–M2.10)

Start with `Scope::for_module(&ast, top)` to resolve compilation-unit parameters,
module parameters, ports, nets, genvars and instance names. A dependency graph
orders parameter values and packed bounds. Module declarations can shadow
compilation-unit parameters. Duplicate declarations and dependency cycles
produce diagnostics with source locations.

Use `Scope::for_instance` to specialize a module. Override expressions use the
parent scope. Parameter types and default expressions use the child scope.
Named and ordered overrides cannot target localparams. Narrowing a parameter
records its name, source span and widths in `Scope::truncations`.

## Expression analysis

- `eval` requires a two-state constant and returns its exact bits and type.
- `analyze` accepts an optional destination type. `analyze_assignment` derives
  it from an assignment target.
- The first pass calculates natural types. The second propagates context into
  arithmetic, bitwise operations, shift data and conditional arms. Comparison
  inputs share a type. Logical operands, selectors, shift amounts and
  concatenation members use their own widths.
- `$clog2` evaluates a self-determined constant as an unsigned bit vector.
  It returns a signed 32-bit integer, zero for zero or one and otherwise
  the bit length of `argument - 1`.
  A runtime argument fails with `E_PARAM`.
- Division and integer power require constants. Division truncates toward
  zero and rejects a zero divisor. Power uses the context-sized base and
  a self-determined nonnegative exponent fitting 32 bits.
- A zero count is allowed for padding inside a positive-width concatenation.
  The repeated expression is still checked. For positive counts the body is
  an unsigned concatenation. Check the width product against 65,536 bits
  before folding or emitting a concatenation of repeated signal IDs.
  Only the body remains in the typed data operands.
- Explicit `wire logic` declarations have the same driver restrictions as
  `wire`. The frontend preserves file directives. The two-state compiler
  has no timing controls or implicit net creation to reset.
- A `TypedExpr` records the natural type, operation type, ordered conversions,
  final type and optional folded value. Static selects record a bit offset.
  Dynamic selects retain the index expression, declared range, stride and
  direction for later lowering. Packed dimensions are ordered outermost first.

The supported subset uses 32-bit unsized integers. Write wider integers with
an explicit size. Plain decimals are signed, based literals use the signed
marker, and unbased '0 and '1 fill the context. Packed widths are limited to
65,536 bits and constant indices and range bounds must fit signed 64 bits.
Values use arbitrary-precision arithmetic with wrapping at the resolved width.

## Combinational lowering

Use `elaborate(&ast)` for a file with one module or
`elaborate_top(&ast, "name")` to select one explicitly. Successful calls
return a validated `ir::WordNetlist` with ports in source order. The builder
checks every driver, reference and combinational dependency before returning.
The CLI selects a top with `synth -top <name>` and emits the validated result with `write_verilog`.

- Continuous drivers include packed wire declaration assignments. Static
  part writes use [one signal per accessed bit](src/lanes.rs). One unpacked
  wire dimension is allowed with unsigned elements and a combined width
  up to 65,536 bits. Split nets require static reads and writes. Every
  consumed bit needs one driver. Inputs cannot be driven internally.
- Procedural writes require whole variables, full-width selects or
  concatenations of these. In combinational processes, a local `for (int ...)` index
  must be fresh. Iterations share the expansion budget with generate and
  instance expansion. Blocking updates see earlier writes. A single
  independent bit addition into an initialized unsigned accumulator
  may use a [balanced modular sum](src/reduction.rs).
- The lowerer follows the expression type plan. A same-width signedness
  change uses a bitwise OR with identical operands because the IR requires
  copy to preserve signedness. Constant subtrees become two-state constants.
- Dynamic reads use normalized offsets, logical right shifts and slices.
  The lowerer checks index domains, including simple constant offsets, for
  possible out-of-bounds reads. It rejects unproven bounds with `E_WIDTH`
  because the IR cannot represent an X result. This conservative check can
  reject valid guarded accesses and indices wider than 64 bits.
- Each `always_comb`, `always @*` or `always @(*)` block tracks current
  values in statement order. A read
  before a covering assignment or an incomplete final assignment gives
  `E_LATCH`. Conditions use nonzero truthiness. If branches merge through
  muxes. Plain case arms use first-match priority and constant patterns.
  A missing default requires proven coverage of the selector domain.

Wildcard processes require at least one runtime signal read from outside
the block's write set. This conservative check excludes constant-only
bodies with an empty event list. The synthesis model compares settled
values after input changes. It does not simulate time-zero scheduling.

## Register inference

Each nonblocking target becomes a word DFF. Every right-hand side reads
pre-edge values. A later write takes priority and a missing write holds state.
Nested if and plain case statements can infer independent enables per register.
Edge-triggered `always` and `always_ff` share these inference rules.
Blocking writes in either form fail with `E_STATE`.

- The clock event must name a one-bit unsigned top input, possibly passed
  directly through one or more input ports. Both clock edges are supported.
- A leading if with constant assignments in its first arm and a normal else
  arm maps to synchronous reset. Other clock-only conditionals become ordinary
  data or enable logic. No signal naming convention is required.
- In a two-edge list the leading if identifies the asynchronous reset
  in either event order. Its polarity must match the reset edge,
  and its resolved signal must be distinct from the clock. The reset arm
  must assign a constant to every register. Active-low
  guards can use `!`, `~` or an explicit comparison to a binary level.
  Reset takes priority over enable. A DFF without reset has no assumed
  power-up value.

### Variable initializers (M14.3)

For each selected packed `reg` or `logic` declaration, resolve a constant
initializer in the specialized destination type. Keep the bits, expression
span and signal ID in a private [candidate](src/lower.rs). The ordinary
driver validator and a DFF check run before publication. Default elaboration
returns `E_RESET` for initialized state. An initializer neither drives
a net nor infers a reset.

`elaborate_with_reset` requires an explicit top, reset input, polarity
and SAT limits. It returns the netlist together with its [reset independence
proof](../../../docs/synth-rs/M14.md#m146--native-induction-and-publication).
Callers must preserve the first-edge assumption. A final independent
constant override on the selected reset input takes priority over
earlier writes. Registers absent from that override retain their
scheduled updates.

## Hierarchy

Select the top explicitly with `elaborate_top` for multi-module files.
Instance ports bind by name or position. All connections must be present.
Input expressions are evaluated in the parent scope. Outputs use explicit
width and sign conversions before driving parent signals.

Generate-if selects one constant branch. Generate-for uses a signed 32-bit
genvar and creates a distinct scope per iteration. Explicit regions share
their enclosing scope. Instance names, generate labels or synthetic ordinals,
and indices form deterministic display names. Only top ports remain in the
netlist. Generated continuous drivers share the enclosing signals.
A selected `$error("message");` fails elaboration with `E_PARAM`.

Recursive instances fail with `E_HIER`. Repeated genvar values, checked step
overflow, more than 32 nested blocks/instances, or more than 16,384 total
block/instance expansions fail with `E_LIMIT`. Failures return no netlist.

## Checks

Run `cargo test -p elaborate` for the Rust tests. The simulator checks
require `iverilog` and `vvp` on PATH. They compare typed parameters and all
1,024 input combinations of each of three small RTL fixtures against Icarus
in strict expression-width mode. The generated register bank is sampled after
reset initialization, on both clock edges and between edges. A test-only
interpreter evaluates the word cells in validator order and supplies the
expected values for a self-checking bench. Icarus runs that bench separately
on the original source and the emitted word-level Verilog. These checks
provide simulation evidence only.

```sh
cargo test -p elaborate --test icarus -- --ignored --nocapture
```

## Synchronous arrays (M7)

Use [memory.sv](../../examples/memory.sv) as the top-level template.
The module may contain parameters, one unsigned `logic` or `reg` array
and one or two clocked processes with dedicated rising-edge clocks.
The read and write clocks may be shared or independent. Use direct ports for an unconditional registered read and a
guarded nonblocking full-word write. The index range starts or ends
at zero, with 2, 4, 8, 16 or 32 entries and exact unsigned addresses.
Words are 1–32 bits. Reads observe old contents on collision. There
is no initialization, reset or read enable. The [lowering](src/memory.rs)
builds enabled registers and a read mux tree. Bit lowering independently
checks the IR 0.3 memory contract. The CLI also runs this proof at
`synth` before permitting word emission.

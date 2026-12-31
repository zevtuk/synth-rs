# Typed RTL storage, hierarchy and processes

`rtl-ir` owns source locations, types, constants, expressions and write targets.
It uses the existing `ir` crate for `SourceSpan` and `IrError`. Neither
frontend is a dependency. Build a design with the checked methods on
`Design`. Call `finish()` to publish immutable, validated Typed RTL.

```rust
use rtl_ir::{Design, Range, Type};

let mut design = Design::new()?;
let file = design.add_file("example.sv", b"8'b10000001")?;
let span = design.add_span(file, 0, 11)?;
let ty = design.add_packed(8, false, &[Range { left: 0, right: 7 }], span)?;
let value = design.add_constant(ty, "10000001", span)?;
assert_eq!(design.constant(value)?.bits(), "10000001");
let Type::Packed(packed) = design.ty(ty)? else { unreachable!() };
assert_eq!(packed.bit_offset(&[0])?, 7);
assert_eq!(packed.bit_offset(&[7])?, 0);
# Ok::<(), rtl_ir::IrError>(())
```

## Construction rules

- Each opaque ID contains a checked design token and a table index. A token
  never repeats in the process, even after the design is dropped. Foreign
  references return `E_REF`. Tokens are internal and must be excluded from
  persistent dumps and cross-design comparisons.
- Register each file once. The design copies its name, byte length and line
  starts. Spans use half-open byte ranges and one-based byte columns. A
  zero-length span at EOF is valid. Reversed or out-of-file ranges give
  `E_SPAN`.
- Packed dimensions run from outermost to innermost. The right bound
  contributes offset zero in each dimension. An empty dimension list uses
  normalized bit indices. `bit_offset` requires one index per dimension.
  Unpacked arrays reference a packed element type and retain separate bounds.
- Zero widths, inconsistent dimensions, arithmetic overflow and out-of-range
  indices give `E_WIDTH`. A valid width above 65,536 bits gives `E_LIMIT`.
  Array bounds are metadata. Registering an array allocates no entries.
- Producers provide exactly one MSB-first ASCII bit per position. Signed
  values use two's complement. Length mismatches give `E_WIDTH` and nonbinary
  digits give `E_UNSUPPORTED`. There is no implicit extension or truncation.

## R2 expressions and assignment targets

Each operation names its result type. Constructors check the operands before
inserting the node. Only earlier nodes in the same design are reachable.
A signal ID identifies a typed declaration in a single instance.

```rust
use rtl_ir::{BinaryOp, Conversion, Design, ExprKind, Step, Target, SignalKind};

let mut d = Design::new()?;
let file = d.add_file("sum.sv", b"q = a + b")?;
let span = d.add_span(file, 0, 9)?;
let byte = d.add_packed(8, false, &[], span)?;
let wide = d.add_packed(9, false, &[], span)?;
let top = d.add_instance(None, "sum", "sum", span)?;
let a = d.add_signal(top, "a", SignalKind::Net, byte, None, span)?;
let b = d.add_signal(top, "b", SignalKind::Net, byte, None, span)?;
let q = d.add_signal(top, "q", SignalKind::Net, wide, None, span)?;
let x = d.add_expr(byte, ExprKind::Read(a), span)?;
let y = d.add_expr(byte, ExprKind::Read(b), span)?;
let widen = [Step { op: Conversion::ZeroExtend, result: wide }];
let x9 = d.convert(x, &widen, span)?;
let y9 = d.convert(y, &widen, span)?;
let sum = d.add_expr(wide, ExprKind::Binary(BinaryOp::Add, x9, y9), span)?;
let target = d.add_lvalue(wide, Target::Signal(q), span)?;
d.check_assignment(target, sum)?;
# Ok::<(), rtl_ir::IrError>(())
```

- `convert` validates each step against its predecessor. Truncation retains
  the low bits and signedness. A separate reinterpretation changes sign.
  A late extension of an eight-bit sum is a valid, different graph. The
  sizing test evaluates both graphs to detect that producer mistake.
- Arithmetic and bitwise operands match the result width and signedness.
  Comparisons and reductions yield an unsigned bit. Normalize conditions
  with `RedOr` and combine truth bits with `And` or `Or`. Shift counts
  have an independent unsigned type.
- `Layout` describes the outermost packed range, bits per element, total
  selected bits and source direction. For `[0:7][2:0]`, selecting two
  elements starting at 3 in the plus direction selects bits 9 through 14.
  The index interval must prove every endpoint safe. The analysis tracks
  constants, value-preserving conversions and nonwrapping addition and
  subtraction. It falls back to the full result domain when needed.
  It rejects unproven bounds and indices wider than 64 bits.
- `write_parts` decomposes nested slices and concatenations in MSB-first
  order. Each part records both destination and RHS offsets from the LSB.
  `check_assignment` checks width, sign and overlapping destinations within
  a write. Distinct array index expressions may still alias. Memory legality,
  coverage and conflicts across statements require later checks.

## R3 hierarchy and processes

Create the top with `add_instance(None, ...)`. Pass its ID as the parent
of each direct child. Each specialization has its own declarations and
ordered ports. The R3 `add_signal` API takes the owner, local name, kind,
type, optional folded initializer and span. Use distinct local names for
expanded generate scopes. The initializer retains its expression span and
never creates a continuous driver or an implicit reset.

```rust
use rtl_ir::{AssignmentKind, Design, ExprKind, Process, ProcessKind,
             SignalKind, StmtKind, Target};

let mut d = Design::new()?;
let file = d.add_file("copy.sv", b"always_comb q = a;")?;
let span = d.add_span(file, 0, 18)?;
let top = d.add_instance(None, "copy", "copy", span)?;
let bit = d.add_packed(1, false, &[], span)?;
let a = d.add_signal(top, "a", SignalKind::Net, bit, None, span)?;
let q = d.add_signal(top, "q", SignalKind::Variable, bit, None, span)?;
let value = d.add_expr(bit, ExprKind::Read(a), span)?;
let target = d.add_lvalue(bit, Target::Signal(q), span)?;
let body = d.add_stmt(top, StmtKind::Assign {
    kind: AssignmentKind::Blocking, target, value,
}, span)?;
let id = d.add_process(Process {
    owner: top, kind: ProcessKind::AlwaysComb, events: vec![], body, span,
})?;
assert_eq!(d.instance(top)?.processes, [id]);
d.check_bindings()?;
# Ok::<(), rtl_ir::IrError>(())
```

- A parent calls `bind` for each direct child port. Convert an input
  expression in the parent before binding. For an output, list the
  conversion steps from the child port to the parent target. Call
  `check_bindings` after construction to catch missing ports.
- Add net declaration assignments with `add_continuous`. Expressions
  containing reads and all lvalues belong to one instance. Only constant
  expressions can be shared freely. Driving an input fails regardless of
  whether the port or driver was recorded first.
- Build statements from leaves to root. Each statement attaches once.
  Preserve first-match case order and distinguish `None` from an explicit
  empty branch. Use folded constant patterns for `Case` and
  [`CheckedCase`](../../../docs/synth-rs/IR_SPEC.md#r36-runtime-case-labels)
  for qualified runtime patterns. Both require the selector's value type. Clocked bodies use nonblocking writes and one or two distinct edge
  signals. Combinational bodies use blocking writes and no edge list.
- These checks cover local construction. R4 validates the entire
  design before publication. Clock and reset recognition, wildcard
  sensitivity, coverage and cross-driver checks still require lowering.

## R4 validation and diagnostic dumps

`Design::validate(&self)` checks a snapshot and leaves the builder open.
`Design::finish(self)` repeats that check and consumes the builder. Only
success returns a `ValidatedDesign`. [Shared lowering](../rtl-lower/README.md) accepts
`&ValidatedDesign`. The frozen view keeps every original ID valid.

```compile_fail
fn mutate(published: &rtl_ir::ValidatedDesign) {
    published.design().add_file("later.sv", b"").unwrap();
}
```

Validation replays the checked constructors into temporary tables using the
same design-local IDs. This costs additional memory proportional to the
design. The first failing stage wins in this order.

1. Check file offsets, spans, types and constants.
2. Rebuild the hierarchy, declaration ownership and ordered ports.
3. Check expressions in dependency order, initializers and targets. Every
   same-table operand must reference an earlier entry. Cycles, forward
   references and dangling operands fail with `E_REF`.
4. Check bindings, continuous assignments and completeness of child ports.
5. Rebuild statement trees and process membership. Reject unattached or
   shared statements and discrepancies in derived metadata.

`ValidatedDesign::dump()` emits text in table order, with local display
indices and ordered operand lists. It excludes addresses, file buffers and
design tokens. Two runs of the same construction must match byte for byte.
Different construction orders can produce different dumps for equivalent
hardware. The accumulator fixture is built directly with the Rust API.
[R5–R11](../../../docs/synth-rs/TypedRTL.md) cover import and hardware inference.

Run these checks from the Cargo workspace.

```sh
cargo test --locked -p rtl-ir
cargo clippy --locked -p rtl-ir --all-targets --no-deps -- -D warnings
cargo fmt --check -p rtl-ir
```

# Technology library · M6.1–M6.2

[IR §7.1](../../../docs/synth-rs/IR_SPEC.md#71-technology-library-model-techlib)
defines the in-memory contract. Call `techlib::parse_liberty(file, text)` with
a source name and UTF-8 text. It returns a validated `TechLibrary` or a
`LibError` with code `E_LIB`, layer `techlib` and a byte position in the
offending group or attribute. Hand-built or modified models must pass
`validate()` before use. Input, output and cell vectors preserve source order.
`library.cell("MUX2")` looks up a cell by its case-sensitive name.

## Accepted Liberty

- One `library(name)` with an optional quoted `revision` and at least one
  `cell(name)`. Each cell requires finite nonnegative numeric `area`
  (decimal or scientific notation), at least one output, and at most 12
  logic inputs to bound each table to 4,096 rows.
- Names match `[A-Za-z_][A-Za-z0-9_]*` and can be quoted in group headers.
  Groups have braces. Attributes use `key : value;` once per key. ASCII
  whitespace, `//` and `/* ... */` comments separate tokens. Quoted strings
  are single-line without escapes.
- `pg_pin(name)` requires `pg_type` of `primary_power` or `primary_ground`.
  Only their names survive. They are implicit supplies outside the logic interface.
- Each `pin(name)` requires `direction` of `input` or `output`.
  Only the clock input may have `clock : true;`. Every output has a quoted
  `function`. Logical inputs may be declared later in the cell.
- Functions accept constants `0` and `1`, logic input names, parentheses,
  inversion (`!A` or `A'`), XOR (`^`), AND (`&` or `*`), OR (`|` or `+`),
  in descending operator precedence. Use explicit operators. The parser
  permits 128 expression calls per function, counting the root, parentheses,
  prefix operands and binary right operands.
- All other groups and attributes fail, including timing, units, buses,
  latches, scan metadata and leakage. Area is the only M6 cost here.

The first input changes fastest. For `MUX2(A,B,S)`, rows 0–3 select A
(`0101`) and rows 4–7 select B (`0011`). This gives table `01010011`.
The two zero-input cells each have a single row. A half adder has separate
tables for sum and carry.

## Single-bit state

One optional `ff(IQ, IQN)` group introduces internal state names. The second
name may be omitted. Exactly one output references `IQ` directly. That
output has no normalized table. Other outputs must depend only on inputs.
All FF inputs must have distinct roles, with no spare inputs.

- Required `clocked_on` is a quoted literal, a pin for rising or an inverted
  pin for falling. Optional asynchronous `clear` or `preset` takes a quoted
  active condition of the same literal form.
- Required `next_state` is a quoted load expression, either a data pin or
  `(E & D) | (!E & IQ)`. The first term loads, the second holds. Invert both
  enable conditions for an active-low enable.
- A synchronous reset can wrap the load as `RUN & LOAD` (clear when RUN is
  false) or `SET | LOAD` (set when SET is true). The control literal comes
  first by convention. Parenthesize a compound LOAD. Only one reset control
  is allowed. Reset takes priority over enable.

These are structural patterns. For example, `RN & D` gives active-low
synchronous clear and data D. Commuting the operands changes the roles.
Unsupported patterns fail even if algebraically equivalent.

## Reproduce the checks

The [24-cell educational library](../../examples/techlib/educational.lib)
uses illustrative area units. Its [Verilog models](../../examples/techlib/educational.v)
provide an independent functional check. From the Cargo workspace run

```sh
cargo test --locked -p techlib
cargo test --locked -p techlib --test simulation -- --include-ignored
yosys -p 'read_liberty -lib examples/techlib/educational.lib'
```

The second command requires Icarus and vvp. It checks every combinational
row and, for each FF, both prior states and every data/control assignment
before and at the active edge. The optional Yosys command checks import.

## Mapped connectivity (M6.3)

Call `techlib::validate_mapped(&net, &lib)` on an
[`ir::MappedNetlist`](../ir/src/mapped.rs). A successful result contains the
sum of instance areas and a deterministic order of combinational output
bits. The validator accepts arbitrary instance order and sparse IDs.
It checks document identity, source spans, nonempty port groups, distinct
drivers and complete named connections. Every bit must be driven. Top-level
inputs drive their own nets, and output ports load existing nets. Constants
require real drivers such as TIE0 and TIE1. Connecting a PG pin is an error.

FF clocks and asynchronous resets must be primary inputs. Synchronous
resets may use internal logic. State outputs start a new cone. For other
outputs, flipping one input at a time in the truth table determines which
inputs the output depends on. This lets the cycle check distinguish feedback
through state from feedback through an extra combinational output.

Structural errors return `E_MAP`, malformed spans return `E_SPAN`, and invalid
libraries return `E_LIB`. Checking the original design's interface and FF
semantics and proving equivalence require the source design as well.

# Technology library · M6 and M8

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
- Timed libraries additionally support the groups below. All other groups
  and attributes fail, including buses, latches, scan metadata and leakage.

The first input changes fastest. For `MUX2(A,B,S)`, rows 0–3 select A
(`0101`) and rows 4–7 select B (`0011`). This gives table `01010011`.
The two zero-input cells each have a single row. A half adder has separate
tables for sum and carry.

## Mixed library import

Use `read_liberty -comb <file>` or `techlib::parse_liberty_comb(file, text)`
to select combinational cells from a mixed file. The Rust result contains
a validated `library` and an `excluded` map keyed by cell name. The CLI
prints the exclusions. Plain `read_liberty` keeps the strict rules above.

The importer excludes entire cells with `dont_use` or `dont_touch` set
to true, FFs, latches, state tables, integrated clock gates and tri-state
outputs. Duplicate names and an empty selection are errors. Retained cells
must validate completely. An unknown attribute or unsupported delay model
in a retained cell fails the import.

The [metadata list](src/liberty/comb.rs) identifies the documentation,
power, operating conditions, wire models and design limits skipped during
import. Analysis assumes one characterized corner, compatible thresholds,
unit slew derating and zero wire load. It does not enforce electrical
limits. Explicit input capacitances are still required. Sequential and
tri-state templates may be present but cannot drive retained timing arcs.

In this mode a pin pair may have multiple `timing ()` groups with a
Boolean `when` expression, explicit `timing_sense` and transition tables.
The conditions must partition all assignments of the other inputs that
allow the related pin to change the output. The truth table verifies the
polarity under each condition. `sdf_cond` is ignored. Analysis considers
all these arcs and maximizes arrival and slew separately per direction,
without propagating case constraints. Iterate `TimingModel.arcs` for
conditional groups. The single-arc lookup rejects ambiguous pairs.

See the [direct import checks](../../benchmarks/NLDM.md#direct-mixed-library-import)
for reproduction commands and measured coverage.

## Liberty timing subset

See [timed.lib](../../examples/techlib/timed.lib) for the seven-cell fixture
and [M8](../../../docs/synth-rs/M8.md) for the pre-layout assumptions.
A file without timing attributes remains an area-only library. A timed
library requires all three declarations at library scope.

```liberty
delay_model : table_lookup;
time_unit : "1ns";
capacitive_load_unit (1, pf);
```

Every input, including clock and reset, requires a finite nonnegative
`capacitance` in the declared unit (pf or ff). Optional paired
`rise_capacitance` and `fall_capacitance` refine directional loads.
Outputs cannot declare capacitance. Each `timing ()` group requires
a quoted `related_pin`. Omitted `timing_type` defaults to combinational.

| Enclosing pin | Related pin | Timing type | Table pair |
|---|---|---|---|
| Logic output | Each input affecting its function | `combinational` | `cell_rise`, `cell_fall` |
| FF state output | Clock | `rising_edge` or `falling_edge` | `cell_rise`, `cell_fall` |
| FF data, enable or synchronous reset | Clock | `setup_rising` or `setup_falling` | `rise_constraint`, `fall_constraint` |

Scalar and load-only tables use one quoted list of finite nonnegative
ns values. Setup requires a scalar. Load curves require at least two
strictly increasing nonnegative samples. The strict reader rejects conditional arcs. Both modes reject hold
checks on retained cells.

[Two-dimensional NLDM tables](../../examples/techlib/nldm.lib) pair
`input_net_transition` and `total_output_net_capacitance` in either
order. Each axis requires at least two finite, increasing nonnegative
coordinates. Tables can override template indices. Each quoted row
corresponds to one index_1 value. Use `arc.rise.at_slew(ns, pf)?`
for bilinear interpolation. Signed propagation samples are legal.
Combinational 2D arcs require paired `rise_transition` and
`fall_transition` tables with nonnegative samples. Supply
`set_input_transition` at primary inputs. Missing upstream slew
(including a scalar FF launch) and extrapolation fail analysis.

```liberty
lu_table_template (load3) {
  variable_1 : total_output_net_capacitance;
  index_1 ("0, 0.1, 0.3");
}
```

Call `cell.require_timing()?` to validate and obtain the model, then
`model.arc("A", "Y")?.max_ns(0.05)?` for the larger interpolated delay
at 0.05 pF. The fixture's BUF returns 0.06 ns. Scalar values are load
independent. Missing data and out-of-range table queries return `E_LIB`.
Each cover uses area. The CLI can compare complete covers by setup slack.

## SDC and timing graph

[Example constraints](../../examples/timing.sdc) target the mapped
[timing module](../../examples/timing.sv) using [timed.lib](../../examples/techlib/timed.lib).
Given a mapped design and its library, construct a snapshot in Rust.

```rust
let constraints = techlib::parse_sdc("timing.sdc", source, &net)?;
let graph = techlib::build_timing_graph(&net, &lib, &constraints)?;
```

The [parser](src/sdc.rs) accepts these commands, separated by newlines or
semicolons. A hash starts a comment through the end of the line.

```text
create_clock [-name NAME] -period NS [-waveform {RISE FALL}] PORT
set_input_delay -clock CLOCK NS PORT
set_input_transition NS PORT
set_output_delay -clock CLOCK NS PORT
set_load PF PORT
```

- Use a single literal identifier or `[get_ports name]` for PORT.
  CLOCK takes a name or `[get_clocks name]`. Either selector can enclose
  its single identifier in braces. Names follow the Liberty identifier
  grammar above. There is no general Tcl evaluation, wildcard, list,
  bit-select, line continuation or quoting syntax.
- Declare one dedicated scalar input clock before any I/O delays. Clock
  options may appear in any order. Name defaults to the port name.
  Waveform defaults to zero and half the period. Require
  `0 <= rise < fall <= period`. Delays may precede the `-clock` option.
  Use finite nonnegative ns and pF values and a positive period.
- Whole-port constraints apply per bit, LSB first. Use input delays only
  for data inputs and output delays and loads only for outputs. Duplicate
  assignments, unknown references and unsupported commands produce
  `E_SDC`. The diagnostic span covers the failing command.
- [Graph construction](src/graph.rs) validates the mapping, library and
  constraints again. Each node represents one mapped bit. Its driver
  is an input, a register launch or logic with incoming delay arcs.
  An empty logic cone denotes a constant. Setup checks attach to the
  constrained nets. Register feedback stops at these boundaries.
- Each physical input pin contributes capacitance once. Each output
  bit adds its external load even when several outputs alias one net.
  Omitted loads add zero external capacitance. Omitted I/O delays stay
  absent, so analysis can flag unconstrained paths. The graph retains
  `combinational_order` for forward and reverse traversal. Rebuild it
  after mapping, library or constraint changes.

## Static timing analysis

`techlib::analyze_timing(&net, &lib, &constraints)?` builds a fresh
validated graph and returns a [TimingReport](src/sta.rs). Times are
relative to the launch edge. The `rising` and `falling` maps use
`BitId` keys and represent launch clock edges. Within each phase, arcs with transition tables track rise and fall
arrivals and required times separately. The Boolean function determines
which edges can propagate. An explicit `timing_sense` must agree.
Each net uses the largest slew per direction across its fanin, which can
come from a different path than the latest arrival. Scalar and load-only
arcs without transition tables retain their worst-delay approximation.

`endpoints` contains the worst timed arrival per capture endpoint
and launch edge sorted by ascending slack. `path(i)` reconstructs
its input or register source and arcs on demand. The endpoint carries
the capture label and deadline. The graph retains the connected pins
and loads. Do not mutate the report or its graph before path lookup.

`worst_slack_ns()` covers timed checks only. Consult `status()` and
`unconstrained` for coverage. One missing input example is retained
per affected endpoint, even beside a known arrival. Output delay
omissions are diagnosed separately. Pure constant cones are listed
under `constant_endpoints`. The [timing contract](../../../docs/synth-rs/IR_SPEC.md#75-pre-layout-setup-analysis)
defines clock windows and exclusions.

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

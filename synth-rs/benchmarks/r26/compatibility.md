# sv2-1.0 compatibility

Each fixture links to its source, configuration or inline matrix entry.
Select an outcome for stage evidence. See [proof boundaries](README.md)
and the [matrix](../r12/matrix.json) for the tested combinations.

| Fixture | Contract | Native | Slang | Outside this row |
|---|---|---|---|---|
| [accumulator](../r0/accumulator.sv) | [R23](../../../docs/synth-rs/IR_SPEC.md#r23-discrete-clock-events) | [mapping:E_MAP](../r12/report.md#L17) | [mapping:E_MAP](../r12/report.md#L18) | Other widths and parameterizations |
| [ports](../r0/ports.sv) | [R12](../../../docs/synth-rs/IR_SPEC.md#33-typed-rtl-ir) | [pass](../r12/report.md#L19) | [pass](../r12/report.md#L20) | Other widths and parameterizations |
| [lanes](../r0/lanes.sv) | [R12](../../../docs/synth-rs/IR_SPEC.md#33-typed-rtl-ir) | [pass](../r12/report.md#L21) | [pass](../r12/report.md#L22) | Other widths and parameterizations |
| [ordering](../r0/ordering.sv) | [R23](../../../docs/synth-rs/IR_SPEC.md#r23-discrete-clock-events) | [mapping:E_MAP](../r12/report.md#L23) | [mapping:E_MAP](../r12/report.md#L24) | Other widths and parameterizations |
| [comb](../../crates/elaborate/tests/fixtures/comb.sv) | [R12](../../../docs/synth-rs/IR_SPEC.md#33-typed-rtl-ir) | [pass](../r12/report.md#L25) | [pass](../r12/report.md#L26) | Other widths and parameterizations |
| [bank](../../crates/elaborate/tests/fixtures/bank.sv) | [R23](../../../docs/synth-rs/IR_SPEC.md#r23-discrete-clock-events) | [mapping:E_MAP](../r12/report.md#L27) | [mapping:E_MAP](../r12/report.md#L28) | Other widths and parameterizations |
| [memory](../../examples/memory.sv) | [R12](../../../docs/synth-rs/IR_SPEC.md#33-typed-rtl-ir) | [pass](../r12/report.md#L29) | [pass](../r12/report.md#L30) | Other widths and parameterizations |
| [startup](../r0/startup.sv) | [R12](../../../docs/synth-rs/IR_SPEC.md#33-typed-rtl-ir) | [pass](../r12/report.md#L31) | [pass](../r12/report.md#L32) | Other widths and parameterizations |
| [casts](../r11/casts.sv) | [R12](../../../docs/synth-rs/IR_SPEC.md#33-typed-rtl-ir) | [pass](../r12/report.md#L33) | [pass](../r12/report.md#L34) | Other widths and parameterizations |
| [arbiter](../external/manifest.json) | [R12](../../../docs/synth-rs/IR_SPEC.md#33-typed-rtl-ir) | [pass](../r12/report.md#L35) | [pass](../r12/report.md#L36) | Other widths and parameterizations |
| [uart_tx](../external/manifest.json) | [R12](../../../docs/synth-rs/IR_SPEC.md#33-typed-rtl-ir) | [pass](../r12/report.md#L37) | [pass](../r12/report.md#L38) | Other widths and parameterizations |
| [unsafe_start](../r12/matrix.json#L96) | [R12](../../../docs/synth-rs/IR_SPEC.md#33-typed-rtl-ir) | [proof:E_EQUIV](../r12/report.md#L39) | [proof:E_EQUIV](../r12/report.md#L40) | Other reset polarities |
| [macro](../r12/matrix.json#L108) | [R13](../../../docs/synth-rs/IR_SPEC.md#33-typed-rtl-ir) | [elaboration:E_UNSUPPORTED](../r12/report.md#L41) | [pass](../r12/report.md#L42) | Includes and compilation units |
| [package](../r12/matrix.json#L119) | [R14](../../../docs/synth-rs/IR_SPEC.md#r14-package-resolution-and-specialization) | [elaboration:E_UNSUPPORTED](../r12/report.md#L43) | [pass](../r12/report.md#L44) | Wildcard imports and type overrides |
| [packed_field](../r12/matrix.json#L130) | [R15](../../../docs/synth-rs/IR_SPEC.md#r15-packed-aggregates-and-integral-casts) | [elaboration:E_UNSUPPORTED](../r12/report.md#L45) | [pass](../r12/report.md#L46) | Unions and assignment patterns |
| [index_write](../r12/matrix.json#L141) | [R16](../../../docs/synth-rs/IR_SPEC.md#r16-fixed-arrays-and-runtime-selectors) | [elaboration:E_UNSUPPORTED](../r12/report.md#L47) | [pass](../r12/report.md#L48) | Out-of-range indices |
| [divide](../r12/matrix.json#L152) | [R17](../../../docs/synth-rs/IR_SPEC.md#r17-packed-operators) | [elaboration:E_UNSUPPORTED](../r12/report.md#L49) | [pass](../r12/report.md#L50) | Zero divisor and signed division |
| [early_exit](../r12/matrix.json#L163) | [R18](../../../docs/synth-rs/IR_SPEC.md#r18-procedural-control-flow) | [elaboration:E_UNSUPPORTED](../r12/report.md#L51) | [pass](../r12/report.md#L52) | Continue and unbounded loops |
| [function](../r12/matrix.json#L174) | [R19](../../../docs/synth-rs/IR_SPEC.md#r19-automatic-calls) | [elaboration:E_UNSUPPORTED](../r12/report.md#L53) | [pass](../r12/report.md#L54) | Tasks and recursive calls |
| [interface](../r12/matrix.json#L185) | [R20](../../../docs/synth-rs/IR_SPEC.md#r20-interfaces-and-modports) | [elaboration:E_UNSUPPORTED](../r12/report.md#L55) | [pass](../r12/report.md#L56) | Modports and interface arrays |
| [gate](../r12/matrix.json#L196) | [R21](../../../docs/synth-rs/IR_SPEC.md#r21-structural-connectivity) | [elaboration:E_UNSUPPORTED](../r12/report.md#L57) | [pass](../r12/report.md#L58) | Strengths and resolved nets |
| [async_ram](../r12/matrix.json#L207) | [R22](../../../docs/synth-rs/IR_SPEC.md#r22-storage-and-images) | [lowering:E_MEMORY](../r12/report.md#L59) | [pass](../r12/report.md#L60) | Multiple ports and byte masks |
| [dual_edge](../r12/matrix.json#L218) | [R23](../../../docs/synth-rs/IR_SPEC.md#r23-discrete-clock-events) | [elaboration:E_UNSUPPORTED](../r12/report.md#L61) | [lowering:E_RESET](../r12/report.md#L62) | Independent clock domains |
| [wildcard](../r12/matrix.json#L229) | [R24](../../../docs/synth-rs/IR_SPEC.md#r24-masks-and-directives) | [elaboration:E_UNSUPPORTED](../r12/report.md#L63) | [pass](../r12/report.md#L64) | Observable unknown data |
| [units](../r13/README.md) | [R13](../../../docs/synth-rs/IR_SPEC.md#33-typed-rtl-ir) | [elaboration:E_UNSUPPORTED](../r12/report.md#L65) | [pass](../r12/report.md#L66) | Arbitrary groups of compilation units |
| [specialize](../r14/README.md) | [R14](../../../docs/synth-rs/IR_SPEC.md#r14-package-resolution-and-specialization) | [elaboration:E_UNSUPPORTED](../r12/report.md#L67) | [pass](../r12/report.md#L68) | Runtime functions, aggregate types and noninteger CLI overrides |
| [aggregate](../r15/README.md) | [R15](../../../docs/synth-rs/IR_SPEC.md#r15-packed-aggregates-and-integral-casts) | [elaboration:E_UNSUPPORTED](../r12/report.md#L69) | [pass](../r12/report.md#L70) | Unpacked, tagged and soft unions, runtime field indices |
| [array_port](../r16/README.md) | [R16](../../../docs/synth-rs/IR_SPEC.md#r16-fixed-arrays-and-runtime-selectors) | [elaboration:E_UNSUPPORTED](../r12/report.md#L71) | [pass](../r12/report.md#L72) | Dynamic arrays, variable-width slices and unproved indices |
| [operators](../r17/README.md) | [R17](../../../docs/synth-rs/IR_SPEC.md#r17-packed-operators) | [elaboration:E_UNSUPPORTED](../r12/report.md#L73) | [pass](../r12/report.md#L74) | Unguarded divisors and negative powers |
| [decisions](../r18/README.md) | [R18](../../../docs/synth-rs/IR_SPEC.md#r18-procedural-control-flow) | [elaboration:E_UNSUPPORTED](../r12/report.md#L75) | [pass](../r12/report.md#L76) | Wildcard masks and dynamic loop bounds |
| [task](../r19/README.md) | [R19](../../../docs/synth-rs/IR_SPEC.md#r19-automatic-calls) | [elaboration:E_UNSUPPORTED](../r12/report.md#L77) | [pass](../r12/report.md#L78) | Recursive calls, ref arguments and timed tasks |
| [modport](../r20/channels.sv) | [R20](../../../docs/synth-rs/IR_SPEC.md#r20-interfaces-and-modports) | [elaboration:E_UNSUPPORTED](../r12/report.md#L79) | [pass](../r12/report.md#L80) | Virtual interfaces and unresolved views |
| [bindings](../r21/wiring.sv) | [R21](../../../docs/synth-rs/IR_SPEC.md#r21-structural-connectivity) | [elaboration:E_UNSUPPORTED](../r12/report.md#L81) | [pass](../r12/report.md#L82) | Strengths, switches and resolved buses |
| [masked_ram](../r22/store.sv) | [R22](../../../docs/synth-rs/IR_SPEC.md#r22-storage-and-images) | [lowering:E_MEMORY](../r12/report.md#L83) | [pass](../r12/report.md#L84) | Cross-clock writes and memories over 4096 bits |
| [domains](../r23/domains.sv) | [R23](../../../docs/synth-rs/IR_SPEC.md#r23-discrete-clock-events) | [pass](../r12/report.md#L85) | [pass](../r12/report.md#L86) | Timing, metastability and unproved startup |
| [directives](../r24/decode.sv) | [R24](../../../docs/synth-rs/IR_SPEC.md#r24-masks-and-directives) | [elaboration:E_UNSUPPORTED](../r12/report.md#L87) | [pass](../r12/report.md#L88) | Observable X/Z data and synthesis assumptions |
| [subsystem](../r25/README.md) | [R25](../../../docs/synth-rs/IR_SPEC.md#r25-external-configurations) | [elaboration:E_SYNTAX](../r12/report.md#L89) | [pass](../r12/report.md#L90) | Full processor core and unpinned configurations |

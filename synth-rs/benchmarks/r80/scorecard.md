# R80 industrial readiness scorecard

**Limited for two-state synthesis. Industrial signoff is blocked.**

All 590 tests passed. [Scope, assumptions and reproduction](README.md).

Source tree `926d52bbbae07fb6fa58c686dcaffb9f98f352f0` on AMD Ryzen 9 3900X 12-Core Processor with 24 logical CPUs.

## Verified CPU runs

Each pair shows serial / parallel. Arithmetic QoR uses matching R66 exports. Ibex uses fresh area and slack measurements.

| Design | Rating | Wall s | Peak MiB | QoR |
|---|---|---:|---:|---|
| add-32 | qualified | 1.15 / 0.58 | 33.7 / 50.8 | 180 cells, 206.95 area, 0.512 ns |
| alu-32 | qualified | 3.15 / 1.22 | 41.8 / 87.1 | 362 cells, 449.01 area, 0.584 ns |
| add-128 | qualified | 3.01 / 1.77 | 50.2 / 98.8 | 824 cells, 928.87 area, 0.807 ns |
| alu-128 | qualified | 14.87 / 6.01 | 83.2 / 234.9 | 1528 cells, 1879.56 area, 0.866 ns |
| default | limited | 45.71 / 41.86 | 620.6 / 632.5 | 443,537.3 µm², pin-load setup -32.547 ns, hold -20.486 ns |
| icache | limited | 53.47 / 54.38 | 661.7 / 680.9 | 803,730.3 µm², pin-load setup -38.370 ns, hold -24.110 ns |

## Isolated two-leaf CUDA kernel

NVIDIA GeForce RTX 2080 Ti, 560.94, 11264 MiB. Times include transfers and verification.

| Batch | Rating | Merges | CPU µs | CUDA µs |
|---|---|---:|---:|---:|
| exhaustive | limited | 1,296 | 1.00 | 99.10 |
| default | limited | 44,830 | 34.90 | 183.80 |
| icache | limited | 49,943 | 39.40 | 228.90 |

## Earlier R79 routed SG13G2 assemblies at 20 ns

The current Ibex exports differ. These typical open results apply only to the earlier assemblies. [All R79 views and endpoint errors](../r79/table.md).

| Design | Rating | Worst setup ns | Worst hold ns | Recovery ns | Slew / cap violations | Route violations |
|---|---|---:|---:|---:|---:|---:|
| default | blocked | -59.405 | -0.862 | -9.280 | 16867 / 233 | 0 |
| icache | blocked | -79.618 | -1.117 | -30.383 | 18104 / 484 | 1 |

## sv2-1.0 fixtures

- native has 10 qualified, 0 limited and 27 blocked.
- slang has 32 qualified, 0 limited and 5 blocked.

| Workload | Native | Slang |
|---|---|---|
| `accumulator` | blocked · mapping:E_MAP | blocked · mapping:E_MAP |
| `ports` | qualified | qualified |
| `lanes` | qualified | qualified |
| `ordering` | blocked · mapping:E_MAP | blocked · mapping:E_MAP |
| `comb` | qualified | qualified |
| `bank` | blocked · mapping:E_MAP | blocked · mapping:E_MAP |
| `memory` | qualified | qualified |
| `startup` | qualified | qualified |
| `casts` | qualified | qualified |
| `arbiter` | qualified | qualified |
| `uart_tx` | qualified | qualified |
| `unsafe_start` | blocked · proof:E_EQUIV | blocked · proof:E_EQUIV |
| `macro` | blocked · elaboration:E_UNSUPPORTED | qualified |
| `package` | blocked · elaboration:E_UNSUPPORTED | qualified |
| `packed_field` | blocked · elaboration:E_UNSUPPORTED | qualified |
| `index_write` | qualified | qualified |
| `divide` | blocked · elaboration:E_UNSUPPORTED | qualified |
| `early_exit` | blocked · elaboration:E_UNSUPPORTED | qualified |
| `function` | blocked · elaboration:E_UNSUPPORTED | qualified |
| `interface` | blocked · elaboration:E_UNSUPPORTED | qualified |
| `gate` | blocked · elaboration:E_UNSUPPORTED | qualified |
| `async_ram` | blocked · lowering:E_MEMORY | qualified |
| `dual_edge` | blocked · elaboration:E_UNSUPPORTED | blocked · lowering:E_RESET |
| `wildcard` | blocked · elaboration:E_UNSUPPORTED | qualified |
| `units` | blocked · elaboration:E_UNSUPPORTED | qualified |
| `specialize` | blocked · elaboration:E_UNSUPPORTED | qualified |
| `aggregate` | blocked · elaboration:E_UNSUPPORTED | qualified |
| `array_port` | blocked · elaboration:E_UNSUPPORTED | qualified |
| `operators` | blocked · elaboration:E_UNSUPPORTED | qualified |
| `decisions` | blocked · elaboration:E_UNSUPPORTED | qualified |
| `task` | blocked · elaboration:E_UNSUPPORTED | qualified |
| `modport` | blocked · elaboration:E_UNSUPPORTED | qualified |
| `bindings` | blocked · elaboration:E_UNSUPPORTED | qualified |
| `masked_ram` | blocked · lowering:E_MEMORY | qualified |
| `domains` | qualified | qualified |
| `directives` | blocked · elaboration:E_UNSUPPORTED | qualified |
| `subsystem` | blocked · elaboration:E_SYNTAX | qualified |

## External SystemVerilog probes

- native has 9 qualified, 1 limited and 18 blocked.
- slang has 21 qualified, 1 limited and 6 blocked.

| Workload | Native | Slang |
|---|---|---|
| `cond_op` | qualified | qualified |
| `concat_op` | qualified | qualified |
| `set_member` | blocked · Set membership | qualified |
| `unpack_stream` | blocked · Streaming concatenation | qualified |
| `idx_pos_part_select` | qualified | qualified |
| `signed_cast` | blocked · Sized cast | qualified |
| `test_add` | blocked · Preprocessor directives | qualified |
| `test_div` | blocked · Preprocessor directives | blocked · Unconstrained divisor |
| `test_shr` | blocked · Preprocessor directives | qualified |
| `lhs_concat_dynamic` | limited · Yosys oracle | limited · Yosys oracle |
| `MyMem` | blocked · Port attribute | blocked · Reset loop using module integer |
| `uut_arrays02` | blocked · Non-ANSI ports | qualified |
| `pcktest3` | blocked · Typedef declarations | qualified |
| `mem_port` | qualified | qualified |
| `cc_stream_filter` | qualified | qualified |
| `cc_onehot` | qualified | qualified |
| `pop16` | qualified | qualified |
| `cc_popcount` | qualified | qualified |
| `cc_heaviside` | blocked · Package declarations | qualified |
| `prim_onehot_enc` | qualified | qualified |
| `prim_secded_22_16_enc` | blocked · Named procedural blocks | qualified |
| `prim_secded_22_16_dec` | blocked · Named procedural blocks | qualified |
| `prim_max_tree` | blocked · Preprocessor directives | blocked · Bitblast proof budget |
| `axi_remap` | blocked · Package declarations | blocked · translate_off region |
| `axi_response` | blocked · Package declarations | qualified |
| `axi_increment` | blocked · Package declarations | qualified |
| `picorv32` | blocked · Preprocessor directives | blocked · parallel_case attribute |
| `cva6_fifo_v3` | blocked · Preprocessor directives | blocked · translate_off region |

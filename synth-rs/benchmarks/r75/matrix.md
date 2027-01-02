# R75 external RTL matrix

| Project | Cases | Native passes | Slang passes |
|---|---:|---:|---:|
| sv-tests | 5 | 3 | 5 |
| yosys | 9 | 0 | 6 |
| common_cells | 5 | 4 | 5 |
| opentitan | 4 | 1 | 3 |
| axi | 3 | 0 | 0 |
| picorv32 | 1 | 0 | 0 |
| cva6 | 1 | 0 | 0 |
| **Total** | 28 | 8 | 19 |

## First blockers

Ranked by distinct projects, then configurations. Multiple tops can share one source.

| Frontend | Blocker | Projects | Cases | Affected configurations |
|---|---|---|---:|---|
| native | Preprocessor directives | cva6, opentitan, picorv32, yosys | 6 | `test_add`, `test_div`, `test_shr`, `prim_max_tree`, `picorv32`, `cva6_fifo_v3` |
| native | Package declarations | axi, common_cells | 4 | `cc_heaviside`, `axi_remap`, `axi_response`, `axi_increment` |
| slang | translate_off region | axi, cva6 | 4 | `axi_remap`, `axi_response`, `axi_increment`, `cva6_fifo_v3` |
| native | Named procedural blocks | opentitan | 2 | `prim_secded_22_16_enc`, `prim_secded_22_16_dec` |
| native | Child output driving array element | yosys | 1 | `mem_port` |
| native | Dynamic concatenated write | yosys | 1 | `lhs_concat_dynamic` |
| native | Non-ANSI ports | yosys | 1 | `uut_arrays02` |
| native | Port attribute | yosys | 1 | `MyMem` |
| native | Set membership | sv-tests | 1 | `set_member` |
| native | Sized cast | yosys | 1 | `signed_cast` |
| native | Streaming concatenation | sv-tests | 1 | `unpack_stream` |
| native | Typedef declarations | yosys | 1 | `pcktest3` |
| slang | Bitblast proof budget | opentitan | 1 | `prim_max_tree` |
| slang | Dynamic concatenated write | yosys | 1 | `lhs_concat_dynamic` |
| slang | Reset loop using module integer | yosys | 1 | `MyMem` |
| slang | Unconstrained divisor | yosys | 1 | `test_div` |
| slang | parallel_case attribute | picorv32 | 1 | `picorv32` |

## Stages

Each cell lists profile, parse, elaboration, import, lowering, mapping, simulation, proof in order. P means passed, R expected rejection, U SAT unknown, T wall timeout and – blocked. A proof can stop the build before mapping. Vectors count observed source samples. See [reference.json](reference.json) for diagnostics and hashes.

| Project | Configuration | Features | Native | Slang | Vectors |
|---|---|---|---|---|---:|
| sv-tests | `cond_op` | SV07, SV10 | `P P P P P P P P` | `P P P P P P P P` | 2 |
| sv-tests | `concat_op` | SV05 | `P P P P P P P P` | `P P P P P P P P` | 16 |
| sv-tests | `set_member` | SV13 | `P R – – – – – –` | `P P P P P P P P` | 16 |
| sv-tests | `unpack_stream` | SV05 | `P R – – – – – –` | `P P P P P P P P` | 64 |
| sv-tests | `idx_pos_part_select` | SV06 | `P P P P P P P P` | `P P P P P P P P` | 146 |
| yosys | `signed_cast` | SV04 | `P R – – – – – –` | `P P P P P P P P` | 32 |
| yosys | `test_add` | SV23, SV24 | `P R – – – – – –` | `P P P P P P P P` | 256 |
| yosys | `test_div` | SV23, SV24, SV25 | `P R – – – – – –` | `P P P R – – – –` | – |
| yosys | `test_shr` | SV23, SV24 | `P R – – – – – –` | `P P P P P P P P` | 256 |
| yosys | `lhs_concat_dynamic` | SV05, SV06, SV07 | `P P R – – – – –` | `P P P R – – – –` | – |
| yosys | `MyMem` | SV08, SV26, SV31 | `P R – – – – – –` | `P P P R – – – –` | – |
| yosys | `uut_arrays02` | SV08, SV26 | `P R – – – – – –` | `P P P P P P P P` | 96 |
| yosys | `pcktest3` | SV06, SV08, SV18, SV21 | `P R – – – – – –` | `P P P P P P P P` | 164 |
| yosys | `mem_port` | SV01, SV21, SV26 | `P P P P R – – –` | `P P P P P P P P` | 1 |
| common_cells | `cc_stream_filter` | SV07 | `P P P P P P P P` | `P P P P P P P P` | 8 |
| common_cells | `cc_onehot` | SV02, SV14, SV21 | `P P P P P P P P` | `P P P P P P P P` | 16 |
| common_cells | `pop16` | SV02, SV14, SV24 | `P P P P P P P P` | `P P P P P P P P` | 146 |
| common_cells | `cc_popcount` | SV02, SV14, SV24 | `P P P P P P P P` | `P P P P P P P P` | 386 |
| common_cells | `cc_heaviside` | SV02, SV16, SV17 | `P R – – – – – –` | `P P P P P P P P` | 32 |
| opentitan | `prim_onehot_enc` | SV02, SV14 | `P P P P P P P P` | `P P P P P P P P` | 64 |
| opentitan | `prim_secded_22_16_enc` | SV06, SV07 | `P R – – – – – –` | `P P P P P P P P` | 146 |
| opentitan | `prim_secded_22_16_dec` | SV06, SV07 | `P R – – – – – –` | `P P P P P P P P` | 152 |
| opentitan | `prim_max_tree` | SV02, SV21, SV23 | `P R – – – – – –` | `P P P P P – – U` | – |
| axi | `axi_remap` | SV17, SV19, SV20, SV22, SV23 | `P R – – – – – –` | `R – – – – – – –` | – |
| axi | `axi_response` | SV11, SV15, SV16, SV17 | `P R – – – – – –` | `R – – – – – – –` | – |
| axi | `axi_increment` | SV04, SV16, SV17 | `P R – – – – – –` | `R – – – – – – –` | – |
| picorv32 | `picorv32` | SV08, SV23, SV26, SV31, SV32 | `P R – – – – – –` | `R – – – – – – –` | – |
| cva6 | `cva6_fifo_v3` | SV02, SV08, SV21, SV23, SV26 | `P R – – – – – –` | `R – – – – – – –` | – |

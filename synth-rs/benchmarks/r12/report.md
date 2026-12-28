# R12 coverage

IEEE 1800-2017 target. One row per fixture and frontend.

Outcomes by success or first failing stage

- elaboration 22
- lowering 3
- mapping 6
- pass 41
- proof 2

See [the runner guide](README.md) for proof scope and known gaps.

| Fixture | Frontend | Outcome | elaboration | import | validation | lowering | mapping | simulation | proof |
|---|---|---|---|---|---|---|---|---|---|
| accumulator | native | mapping:E_MAP | pass | n/a | pass | pass | E_MAP | pass | pass |
| accumulator | slang | mapping:E_MAP | pass | pass | pass | pass | E_MAP | pass | pass |
| ports | native | pass | pass | n/a | pass | pass | pass | pass | pass |
| ports | slang | pass | pass | pass | pass | pass | pass | pass | pass |
| lanes | native | pass | pass | n/a | pass | pass | pass | pass | pass |
| lanes | slang | pass | pass | pass | pass | pass | pass | pass | pass |
| ordering | native | mapping:E_MAP | pass | n/a | pass | pass | E_MAP | pass | pass |
| ordering | slang | mapping:E_MAP | pass | pass | pass | pass | E_MAP | pass | pass |
| comb | native | pass | pass | n/a | pass | pass | pass | pass | pass |
| comb | slang | pass | pass | pass | pass | pass | pass | pass | pass |
| bank | native | mapping:E_MAP | pass | n/a | pass | pass | E_MAP | pass | pass |
| bank | slang | mapping:E_MAP | pass | pass | pass | pass | E_MAP | pass | pass |
| memory | native | pass | pass | n/a | pass | pass | pass | pass | pass |
| memory | slang | pass | pass | pass | pass | pass | pass | pass | pass |
| startup | native | pass | pass | n/a | pass | pass | pass | pass | pass |
| startup | slang | pass | pass | pass | pass | pass | pass | pass | pass |
| casts | native | pass | pass | n/a | pass | pass | pass | pass | pass |
| casts | slang | pass | pass | pass | pass | pass | pass | pass | pass |
| arbiter | native | pass | pass | n/a | pass | pass | pass | pass | pass |
| arbiter | slang | pass | pass | pass | pass | pass | pass | pass | pass |
| uart_tx | native | pass | pass | n/a | pass | pass | pass | pass | pass |
| uart_tx | slang | pass | pass | pass | pass | pass | pass | pass | pass |
| unsafe_start | native | proof:E_EQUIV | pass | n/a | pass | pass | - | - | E_EQUIV |
| unsafe_start | slang | proof:E_EQUIV | pass | pass | pass | pass | - | - | E_EQUIV |
| macro | native | elaboration:E_UNSUPPORTED | E_UNSUPPORTED | n/a | - | - | - | - | - |
| macro | slang | pass | pass | pass | pass | pass | pass | pass | pass |
| package | native | elaboration:E_UNSUPPORTED | E_UNSUPPORTED | n/a | - | - | - | - | - |
| package | slang | pass | pass | pass | pass | pass | pass | pass | pass |
| packed_field | native | elaboration:E_UNSUPPORTED | E_UNSUPPORTED | n/a | - | - | - | - | - |
| packed_field | slang | pass | pass | pass | pass | pass | pass | pass | pass |
| index_write | native | elaboration:E_UNSUPPORTED | E_UNSUPPORTED | n/a | - | - | - | - | - |
| index_write | slang | pass | pass | pass | pass | pass | pass | pass | pass |
| divide | native | elaboration:E_UNSUPPORTED | E_UNSUPPORTED | n/a | - | - | - | - | - |
| divide | slang | pass | pass | pass | pass | pass | pass | pass | pass |
| early_exit | native | elaboration:E_UNSUPPORTED | E_UNSUPPORTED | n/a | - | - | - | - | - |
| early_exit | slang | pass | pass | pass | pass | pass | pass | pass | pass |
| function | native | elaboration:E_UNSUPPORTED | E_UNSUPPORTED | n/a | - | - | - | - | - |
| function | slang | pass | pass | pass | pass | pass | pass | pass | pass |
| interface | native | elaboration:E_UNSUPPORTED | E_UNSUPPORTED | n/a | - | - | - | - | - |
| interface | slang | pass | pass | pass | pass | pass | pass | pass | pass |
| gate | native | elaboration:E_UNSUPPORTED | E_UNSUPPORTED | n/a | - | - | - | - | - |
| gate | slang | pass | pass | pass | pass | pass | pass | pass | pass |
| async_ram | native | lowering:E_MEMORY | pass | n/a | pass | E_MEMORY | - | - | - |
| async_ram | slang | pass | pass | pass | pass | pass | pass | pass | pass |
| dual_edge | native | elaboration:E_UNSUPPORTED | E_UNSUPPORTED | n/a | - | - | - | - | - |
| dual_edge | slang | lowering:E_RESET | pass | pass | pass | E_RESET | - | - | - |
| wildcard | native | elaboration:E_UNSUPPORTED | E_UNSUPPORTED | n/a | - | - | - | - | - |
| wildcard | slang | pass | pass | pass | pass | pass | pass | pass | pass |
| units | native | elaboration:E_UNSUPPORTED | E_UNSUPPORTED | n/a | - | - | - | - | - |
| units | slang | pass | pass | pass | pass | pass | pass | pass | pass |
| specialize | native | elaboration:E_UNSUPPORTED | E_UNSUPPORTED | n/a | - | - | - | - | - |
| specialize | slang | pass | pass | pass | pass | pass | pass | pass | pass |
| aggregate | native | elaboration:E_UNSUPPORTED | E_UNSUPPORTED | n/a | - | - | - | - | - |
| aggregate | slang | pass | pass | pass | pass | pass | pass | pass | pass |
| array_port | native | elaboration:E_UNSUPPORTED | E_UNSUPPORTED | n/a | - | - | - | - | - |
| array_port | slang | pass | pass | pass | pass | pass | pass | pass | pass |
| operators | native | elaboration:E_UNSUPPORTED | E_UNSUPPORTED | n/a | - | - | - | - | - |
| operators | slang | pass | pass | pass | pass | pass | pass | pass | pass |
| decisions | native | elaboration:E_UNSUPPORTED | E_UNSUPPORTED | n/a | - | - | - | - | - |
| decisions | slang | pass | pass | pass | pass | pass | pass | pass | pass |
| task | native | elaboration:E_UNSUPPORTED | E_UNSUPPORTED | n/a | - | - | - | - | - |
| task | slang | pass | pass | pass | pass | pass | pass | pass | pass |
| modport | native | elaboration:E_UNSUPPORTED | E_UNSUPPORTED | n/a | - | - | - | - | - |
| modport | slang | pass | pass | pass | pass | pass | pass | pass | pass |
| bindings | native | elaboration:E_UNSUPPORTED | E_UNSUPPORTED | n/a | - | - | - | - | - |
| bindings | slang | pass | pass | pass | pass | pass | pass | pass | pass |
| masked_ram | native | lowering:E_MEMORY | pass | n/a | pass | E_MEMORY | - | - | - |
| masked_ram | slang | pass | pass | pass | pass | pass | pass | pass | pass |
| domains | native | pass | pass | n/a | pass | pass | pass | pass | pass |
| domains | slang | pass | pass | pass | pass | pass | pass | pass | pass |
| directives | native | elaboration:E_UNSUPPORTED | E_UNSUPPORTED | n/a | - | - | - | - | - |
| directives | slang | pass | pass | pass | pass | pass | pass | pass | pass |
| subsystem | native | elaboration:E_SYNTAX | E_SYNTAX | n/a | - | - | - | - | - |
| subsystem | slang | pass | pass | pass | pass | pass | pass | pass | pass |

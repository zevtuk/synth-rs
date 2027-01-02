# R81 · Routed buffer trials

Each pair shows original → buffered. [Methods and limitations](README.md).

Measured on AMD Ryzen 9 3900X 12-Core Processor with 24 logical CPUs.
sta 3.2.0 · openroad 27Q1-36-g7327163d41 · yosys Yosys 0.71+207 (git sha1 1813f7b2b, Release, Clang /usr/bin/clang++ 21.1.8)

## default · Keep original

Selected flat SHA-256 `edcfc9f463ee82c5b1322544c214fbbdace97732adb978bb63d720df4281cc8f`.

| Assembly | Flat µm² | Routed µm² | Place through global s | Route and extract s | Peak MiB | DRC |
|---|---:|---:|---:|---:|---:|---:|
| Original | 443,537.3 | 462,013.4 | 22.66 | 941.62 | 1201.5 | 0 |
| Buffered | 447,412.9 | 465,927.0 | 31.77 | 924.60 | 1163.7 | 0 |

### Typical open driver loads

| Driver | Sinks | Buffers | Root fanout | Global pF | Routed pF |
|---|---:|---:|---:|---:|---:|
| `rst_ni` | 1822 | 122 | 8 | 16.572 → 0.477 | 15.603 → 0.423 |
| `__synth_logic._u26310.ff/Q` | 647 | 44 | 3 | 4.819 → 0.075 | 4.398 → 0.077 |
| `__synth_logic._u26305.ff/Q` | 519 | 36 | 3 | 3.920 → 0.087 | 3.639 → 0.078 |
| `__synth_logic._u51/Y` | 486 | 33 | 2 | 3.739 → 0.010 | 3.432 → 0.009 |
| `__synth_logic._u48/Y` | 480 | 32 | 2 | 3.593 → 0.011 | 3.318 → 0.010 |

Of 267 added outputs, 0 exceed 0.30 pF after routing. Maximum load is 0.282 pF.

### Regressions at the routed decision point

- typ/open/routed has 4 regressions including latch_setup, gated_hold, removal, latch_hold.
- typ/functional/routed has 3 regressions including latch_setup, gated_hold, removal.
- slow/open/routed has 5 regressions including latch_setup, root_hold, gated_hold, removal, latch_hold.
- slow/functional/routed has 3 regressions including latch_setup, gated_hold, removal.

### Slack in ns and electrical violation counts

Setup and hold show the worse of root and gated clocks. The decision checks each clock, latch and SRAM arc separately.

| View | Setup | Hold | Recovery | Removal | Slew | Cap |
|---|---:|---:|---:|---:|---:|---:|
| typ/open/flat | -32.547 → -20.812 | -20.486 → -20.486 | 17.867 → 17.525 | -20.944 → -20.636 | 7324 → 5188 | 46 → 42 |
| typ/open/placed | -83.354 → -64.789 | -38.568 → -39.639 | -27.404 → 16.456 | -17.466 → -39.313 | 18640 → 12557 | 229 → 233 |
| typ/open/cts | -74.236 → -35.328 | -0.749 → -0.716 | -29.942 → 16.562 | 20.477 → 0.547 | 15531 → 10402 | 228 → 232 |
| typ/open/global | -72.682 → -38.823 | -1.003 → -0.962 | -22.592 → 16.876 | 13.199 → 0.116 | 17117 → 11109 | 242 → 243 |
| typ/open/routed | -72.150 → -36.662 | -0.836 → -0.843 | -17.566 → 17.287 | 3.526 → -0.166 | 15542 → 10463 | 233 → 229 |
| typ/functional/flat | -32.547 → -20.812 | -20.486 → -20.486 | 17.867 → 17.525 | -20.944 → -20.636 | 7324 → 5188 | 46 → 42 |
| typ/functional/placed | -83.354 → -64.789 | -38.568 → -39.639 | -27.404 → 16.456 | -17.466 → -39.313 | 18640 → 12557 | 229 → 233 |
| typ/functional/cts | -74.236 → -35.328 | -0.749 → -0.716 | -29.942 → 16.562 | 20.477 → 0.547 | 15531 → 10402 | 228 → 232 |
| typ/functional/global | -72.682 → -38.823 | -1.003 → -0.962 | -22.592 → 16.876 | 13.199 → 0.116 | 17117 → 11109 | 242 → 243 |
| typ/functional/routed | -72.150 → -36.662 | -0.836 → -0.843 | -17.566 → 17.287 | 3.526 → -0.166 | 15542 → 10463 | 233 → 229 |
| slow/open/flat | -59.486 → -41.464 | -31.185 → -31.185 | 17.781 → 17.270 | -32.100 → -31.635 | 9700 → 7564 | 38 → 34 |
| slow/open/placed | -178.474 → -123.415 | -60.098 → -60.787 | -27.079 → 16.013 | -36.444 → -61.219 | 23350 → 18462 | 216 → 218 |
| slow/open/cts | -130.187 → -79.103 | -1.268 → -1.227 | -27.088 → 16.216 | 20.941 → 0.321 | 21188 → 16308 | 215 → 216 |
| slow/open/global | -147.896 → -89.958 | -1.576 → -1.519 | -19.877 → 16.550 | 13.330 → -0.155 | 22711 → 17336 | 237 → 236 |
| slow/open/routed | -127.599 → -80.048 | -1.371 → -1.375 | -15.276 → 17.013 | 3.244 → -0.447 | 21387 → 16360 | 223 → 223 |
| slow/functional/flat | -59.486 → -41.464 | -31.185 → -31.185 | 17.781 → 17.270 | -32.100 → -31.635 | 9700 → 7564 | 38 → 34 |
| slow/functional/placed | -178.474 → -123.415 | -60.098 → -60.787 | -27.079 → 16.013 | -36.444 → -61.219 | 23350 → 18462 | 216 → 218 |
| slow/functional/cts | -130.187 → -79.103 | -1.268 → -1.227 | -27.088 → 16.216 | 20.941 → 0.321 | 21188 → 16308 | 215 → 216 |
| slow/functional/global | -147.896 → -89.958 | -1.576 → -1.519 | -19.877 → 16.550 | 13.330 → -0.155 | 22711 → 17336 | 237 → 236 |
| slow/functional/routed | -127.599 → -80.048 | -1.371 → -1.375 | -15.276 → 17.013 | 3.244 → -0.447 | 21387 → 16360 | 223 → 223 |

## icache · Keep original

Selected flat SHA-256 `403a824cb473f665c44a1b22ac4adf5226fa517108d4eba78cc94676191847e7`.

| Assembly | Flat µm² | Routed µm² | Place through global s | Route and extract s | Peak MiB | DRC |
|---|---:|---:|---:|---:|---:|---:|
| Original | 803,730.3 | 823,117.2 | 28.78 | 1149.67 | 1206.5 | 4 |
| Buffered | 807,678.4 | 826,963.7 | 40.76 | 1147.85 | 1265.7 | 145 |

Original router findings include 4 × Metal Spacing.

Buffered router findings include 97 × Short, 48 × Metal Spacing.

### Typical open driver loads

| Driver | Sinks | Buffers | Root fanout | Global pF | Routed pF |
|---|---:|---:|---:|---:|---:|
| `rst_ni` | 1904 | 127 | 8 | 17.402 → 0.389 | 16.565 → 0.322 |
| `__synth_logic._u27349.ff/Q` | 647 | 44 | 3 | 4.793 → 0.021 | 4.522 → 0.020 |
| `__synth_logic._u27344.ff/Q` | 519 | 36 | 3 | 4.032 → 0.049 | 3.746 → 0.042 |
| `__synth_logic._u198/Y` | 486 | 33 | 2 | 3.732 → 0.013 | 3.538 → 0.014 |
| `__synth_logic._u196/Y` | 480 | 32 | 2 | 3.580 → 0.010 | 3.355 → 0.009 |

Of 272 added outputs, 2 exceed 0.30 pF after routing. Maximum load is 0.341 pF.

### Regressions at the routed decision point

- routing violations
- router shorts
- typ/open/routed has 14 regressions including removal, bank0_ADDR_hold, bank0_WEN_hold, bank0_REN_hold, bank0_DOUT_hold, bank1_ADDR_hold.
- typ/functional/routed has 16 regressions including root_hold, removal, latch_hold, bank0_ADDR_hold, bank0_WEN_hold, bank0_REN_hold.
- slow/open/routed has 13 regressions including removal, bank0_ADDR_hold, bank0_WEN_hold, bank0_REN_hold, bank0_DOUT_hold, bank1_ADDR_hold.
- slow/functional/routed has 15 regressions including root_hold, removal, latch_hold, bank0_ADDR_hold, bank0_WEN_hold, bank0_REN_hold.

### Slack in ns and electrical violation counts

Setup and hold show the worse of root and gated clocks. The decision checks each clock, latch and SRAM arc separately.

| View | Setup | Hold | Recovery | Removal | Slew | Cap |
|---|---:|---:|---:|---:|---:|---:|
| typ/open/flat | -38.370 → -27.407 | -24.110 → -24.110 | 17.867 → 17.520 | -24.677 → -24.369 | 9241 → 7105 | 64 → 60 |
| typ/open/placed | -130.655 → -90.603 | -53.197 → -50.641 | -38.666 → 17.598 | -30.760 → -48.529 | 20010 → 15887 | 471 → 371 |
| typ/open/cts | -84.162 → -44.794 | -0.951 → -0.928 | -49.270 → 16.780 | 8.392 → 0.144 | 17412 → 13331 | 470 → 370 |
| typ/open/global | -97.465 → -50.515 | -1.442 → -1.448 | -64.642 → 17.258 | 7.429 → -0.557 | 19272 → 15117 | 541 → 480 |
| typ/open/routed | -85.550 → -45.300 | -1.097 → -1.079 | -72.392 → 17.382 | 1.483 → -0.550 | 18391 → 13743 | 500 → 441 |
| typ/functional/flat | -38.370 → -27.407 | -24.110 → -24.110 | 17.867 → 17.520 | -24.677 → -24.369 | 9241 → 7105 | 64 → 60 |
| typ/functional/placed | -130.655 → -90.603 | -53.197 → -50.641 | -38.666 → 17.598 | -30.760 → -48.529 | 20010 → 15887 | 471 → 371 |
| typ/functional/cts | -84.162 → -44.794 | -0.951 → -0.928 | -49.270 → 16.780 | 8.392 → 0.144 | 17412 → 13331 | 470 → 370 |
| typ/functional/global | -97.465 → -50.515 | -1.442 → -1.448 | -64.642 → 17.258 | 7.429 → -0.557 | 19272 → 15117 | 541 → 480 |
| typ/functional/routed | -85.550 → -45.300 | -1.097 → -1.079 | -72.392 → 17.382 | 1.483 → -0.550 | 18391 → 13743 | 500 → 441 |
| slow/open/flat | -69.500 → -52.838 | -36.688 → -36.688 | 17.781 → 17.262 | -37.808 → -37.344 | 12331 → 10195 | 56 → 52 |
| slow/open/placed | -214.778 → -165.279 | -79.026 → -76.072 | -42.622 → 17.113 | -54.254 → -74.702 | 28547 → 22057 | 456 → 356 |
| slow/open/cts | -141.627 → -92.921 | -1.556 → -1.531 | -45.431 → 16.384 | 8.200 → -0.133 | 26002 → 19480 | 454 → 356 |
| slow/open/global | -161.653 → -101.517 | -2.142 → -2.160 | -60.145 → 16.897 | 7.148 → -0.982 | 27035 → 20807 | 535 → 466 |
| slow/open/routed | -145.581 → -94.182 | -1.726 → -1.713 | -66.528 → 17.047 | 0.984 → -0.991 | 25645 → 20259 | 491 → 429 |
| slow/functional/flat | -69.500 → -52.838 | -36.688 → -36.688 | 17.781 → 17.262 | -37.808 → -37.344 | 12331 → 10195 | 56 → 52 |
| slow/functional/placed | -214.778 → -165.279 | -79.026 → -76.072 | -42.622 → 17.113 | -54.254 → -74.702 | 28547 → 22057 | 456 → 356 |
| slow/functional/cts | -141.627 → -92.921 | -1.556 → -1.531 | -45.431 → 16.384 | 8.200 → -0.133 | 26002 → 19480 | 454 → 356 |
| slow/functional/global | -161.653 → -101.517 | -2.142 → -2.160 | -60.145 → 16.897 | 7.148 → -0.982 | 27035 → 20807 | 535 → 466 |
| slow/functional/routed | -145.581 → -94.182 | -1.726 → -1.713 | -66.528 → 17.047 | 0.984 → -0.991 | 25645 → 20259 | 491 → 429 |

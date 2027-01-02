# R77 · Simultaneous packed writes

Both Typed RTL frontends now accept the pinned Yosys
[`lhs_concat_dynamic.sv`](https://github.com/YosysHQ/yosys/blob/890d930490ade901aa9cd5f9406ac8a476d7964f/tests/verilog/lhs_concat_dynamic.sv)
from the [R75 archive](../r75/manifest.json). In
`{bit_target[idx], idx} = data[2:0]`, the old `idx` selects the bit.
Changing destination order must preserve that selection. The shared
[builder](../../crates/rtl-ir/src/assignment.rs) samples both indices and
the sized RHS before emitting independent stores.

## Behavior and limits

- Nested packed concatenations can combine static members with bounded
  bit and fixed-width indexed selections on static packed bases. Both
  blocking and nonblocking stores preserve the pre-assignment values.
  The native frontend also accepts standalone bounded packed writes.
- Both paths reject possible aliases, incomplete combinational writes,
  unproved bounds and expansion above 16,384 alternatives. The overlap
  test uses enclosing ranges and can conservatively reject correlated
  indices. A dynamic unpacked destination mixed with these packed members
  remains outside this profile.
- For the repeated whole scalar in the pinned example we chose Yosys
  source order. A direct `{y,y}=a` probe with local Yosys 0.71+207
  selects `a[0]`. Icarus selects `a[1]`. Avoid that construct for
  portable RTL. The five upstream assertions alone cannot distinguish
  these choices because both sides repeat the scalar.
- [Rust regressions](../../crates/rtl-lower/tests/destinations.rs) compare
  each lowering with explicit wiring or cases by SAT. They include an
  ascending vector, signed extension before splitting, truncation and
  wrapping selector arithmetic, arbitrary initial state and the rejected
  boundaries above. Four-state behavior remains outside the proof.

## Evidence

The upstream [Yosys test](https://github.com/YosysHQ/yosys/blob/890d930490ade901aa9cd5f9406ac8a476d7964f/tests/verilog/lhs_concat_dynamic.ys)
requires all five flags to be high. Each generated word and gate netlist
passed [all 262,144 inputs](pinned_tb.sv). Both mapped to a single TIE1
of area 0.25 and passed bitblast-to-mapped equivalence. The R75 stable
replay now passes 9 of 27 native and 19 of 27 slang configurations.
The 256-bit population-count stress test was omitted.

**Source simulator disagreement.** With the unmodified source, Icarus
14 development produced 39 matching vectors out of 148. Only the old
index and nested index checks differed. Verilator 5.055 development
passed lint but generated C++ that failed to compile for the repeated
scalar. R75 therefore records the Yosys assertions as the oracle for
this one row, leaves source simulation null and checks the gates on the
same 148 inputs. The pinned source is unchanged.

For timing, [update.sv](update.sv) writes a four-bit sum into one of two
lanes while replacing the selector. [expanded.sv](expanded.sv) uses an
explicit case supported before R77. The control source and all four
word and four gate exports passed [131,072 inputs each](update_tb.sv).
The unused clock port provides the 1 ns reference for all nine
combinational outputs. Delay is period minus worst slack with the
[synthetic timed library](../../examples/techlib/timed.lib) and
[fixed constraints](update.sdc).

| Frontend | Form | Delay (ns) | Area (library units) | Median CLI (ms) |
|---|---|---:|---:|---:|
| Native | Explicit case | 0.873 | 62.5 | 31.706 |
| Native | Indexed concat | 0.873 | 62.5 | 27.567 |
| Slang | Explicit case | 0.873 | 62.5 | 30.911 |
| Slang | Indexed concat | 0.873 | 62.5 | 30.276 |

[Measurements](results.json) include five fresh release CLI processes per
row, from launch through mapping, proof and export, excluding simulation.
Runs on the Ryzen 9 3900X under WSL2 shared the host with other tests.
Treat the small runtime differences as descriptive. CI checks hashes,
proof, vector counts, area and delay without a runtime threshold.

## Replay

Run in the Cargo workspace with Icarus, Verilator and a fresh output directory.

```sh
export SLANG_PREFIX="$PWD/build/install"
cargo test --locked --release -p rtl-lower --features slang --test destinations
cargo build --locked --release -p synth-rs-cli --features slang
python3 -B benchmarks/r77/run.py build/r77-check --slang --check
```

Omit both slang flags for a native build. Omit `--check` to collect five
samples per design in the output directory.

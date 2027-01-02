# R76 · Structural array drivers and bounded reads

The pinned Yosys `mem_port` case now passes native synthesis, mapping,
source-to-gate simulation and mapped equivalence. Its single child drives
an unpacked array element with 0xA. Native previously treated that variable
as a memory and rejected the connection. The existing typed RTL already
describes the driver and index. Shared lowering can use the existing wire
lanes without changing the IR.

[Contract](../../../docs/synth-rs/IR_SPEC.md#r76-structural-unpacked-arrays) ·
[Storage tests](../../crates/rtl-lower/tests/structural_arrays.rs) ·
[Measurements](results.json) · [R75 executable comparison](before.json)

## Behavior and evidence

- Constant structural destinations support disjoint slices, nonzero bounds
  and either declaration direction. Overlap is checked on normalized bits.
  Tests include syntactically different indices naming the same row,
  missing drivers, a loop, mixed drivers and overlapping clocked writes.
- A bounded runtime read selects rows in logical address order. The
  unflattened path accepts unsigned exact-width indices, zero-based depths
  2, 4, 8, 16 and 32, and up to 4,096 bits. The same mux tree handles
  eligible whole-row reads of split packed signals produced by slang.
  Other packed windows retain their previous lowering. Structural
  destinations require constant indices.
- [The explicit bank](bank.sv) stores each word in a child register.
  [The inferred control](../r28/dual.sv) uses a single read-first array.
  Both have separate rising-edge clocks, a full-word write enable, one
  registered read and no initialization. Simultaneous accesses to the
  same row return the old word. Structural wiring adds no storage or
  collision priority.
- The Rust tests attach an independent memory specification to the 4×8
  structural bank for both frontends and both declaration directions.
  They prove the implementation for arbitrary prior state. Exchanging
  two row identities must break the proof. Production structural banks
  remain explicit registers. Only the qualified inferred 4×8 case exports
  the functional RAM macro. Other macro requests fail.
- [Waveform checks](tb.sv) initialize every row by writes, then exercise
  every address pair, enable and clock event combination four times.
  Source, word, bit and gate implementations check output stability and
  values over 512 events at 4×8 and 8,192 at 16×8. The 4×8 inferred
  macro also runs the same test. Every mapping requires a completed
  mapped equivalence proof.
- The [R75 archive](../r75/matrix.md) stays historical. The [reviewed
  update](../r75/updates.json) changes only native `mem_port`. Replay of
  the 27 non-stress cases gave 8 native and 18 slang passes. All other
  outcomes matched, including the maximum-tree proof limit. The separate
  256-bit population-count stress case was omitted.

## Area and build cost

Each row gives the median wall time and maximum child RSS of five fresh
processes. Runs alternate the two implementations. Timing includes GNU
time, startup, synthesis, three exports, mapping and proofs. It excludes
simulation. The educational library provides illustrative area units
without delay characterization. The two implementations have equal
mapped area and cell counts at each size.

| Path | Rows × bits | Cells | Registers | Area | Median ms | Peak MiB |
|---|---|---:|---:|---:|---:|---:|
| Native inferred | 4×8 | 124 | 40 | 258.5 | 31.43 | 16.76 |
| Native explicit | 4×8 | 124 | 40 | 258.5 | 33.97 | 16.78 |
| Slang inferred | 4×8 | 124 | 40 | 258.5 | 33.92 | 17.89 |
| Slang explicit | 4×8 | 124 | 40 | 258.5 | 35.71 | 18.06 |
| Native inferred | 16×8 | 543 | 136 | 1012.5 | 139.16 | 20.41 |
| Native explicit | 16×8 | 543 | 136 | 1012.5 | 133.06 | 20.87 |
| Slang inferred | 16×8 | 543 | 136 | 1012.5 | 141.22 | 21.56 |
| Slang explicit | 16×8 | 543 | 136 | 1012.5 | 142.40 | 22.73 |

### Slang bank comparison with R75

The earlier packed path computed an offset and shifted the whole bank.
Using the row mux directly reduced intermediate bit cells from 3,541 to
262 at 4×8 and from 5,055 to 1,140 at 16×8. A separate `stat` check after
mapping showed unchanged AIG depths of four and eight. Mapped gate ordering
changed. Both implementations passed the same functional checks.

| Explicit bank | R75 ms | R76 ms | Speedup | R75 peak MiB | R76 peak MiB |
|---|---:|---:|---:|---:|---:|
| 4×8 | 184.81 | 35.71 | 5.18× | 29.84 | 18.06 |
| 16×8 | 340.28 | 142.40 | 2.39× | 35.36 | 22.73 |

Keep the bounded mux optimization. The speedups apply to these explicit
banks on this host. The measurements do not establish a timing improvement
in silicon or qualify general multiwriter RAMs.

## Replay

Measured on Ryzen 9 3900X, WSL2 Ubuntu 26.04, 15.6 GiB, Rust 1.101.0,
slang v9.1, Python 3.14.4 and Icarus 14 development. The base was
`52c07b84` plus the R66–R76 workspace changes. The two JSON files record
the tested executable hashes. Use GNU time and fresh output directories.

```sh
export SLANG_PREFIX="$PWD/build/install"
cargo test --locked --release -p rtl-lower --features slang --test structural_arrays
cargo build --locked --release -p synth-rs-cli --features slang
python3 -B benchmarks/r76/run.py build/r76-banks --slang
python3 -B benchmarks/r75/run.py build/r76-external --check --skip-stress
```

Use `--check` on the R76 runner for a single CI repetition with area,
cell and register checks. Omit `--slang` for a native build. To reproduce
the earlier slang measurements with a saved R75 executable, run
`python3 -B benchmarks/r76/run.py build/r76-prior --prior /path/to/r75-cli`.

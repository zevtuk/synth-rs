# P5 synthesis runtime

The [paired measurements](runtime-reference.json) compare P4 with P5 using
one or three carry candidates at a time. Each invocation starts a fresh
release CLI, reads the same Nangate library, uses a 1 ns period, performs
automatic selection, reports timing, proves equivalence and writes Verilog.
The harness runs one invocation at a time in forward then reverse order.
Times below are the mean of two wall times in seconds. RSS is peak process
memory in MiB averaged over the same runs. The machine was shared, and two
samples do not resolve small differences.

| Design | P4 s | P5 serial s | P5 parallel s | Speedup vs P4 | P4 MiB | Serial MiB | Parallel MiB |
|---|---:|---:|---:|---:|---:|---:|---:|
| alu-128 | 14.041 | 11.557 | 5.879 | 2.39× | 73.5 | 75.4 | 188.2 |
| add-128 | 3.579 | 3.019 | 1.561 | 2.29× | 40.9 | 41.8 | 92.3 |
| alu-64 | 5.086 | 4.745 | 2.168 | 2.35× | 46.5 | 47.5 | 103.5 |
| add-64 | 1.941 | 1.786 | 1.221 | 1.59× | 30.4 | 30.4 | 57.5 |
| alu-32 | 2.425 | 2.264 | 1.201 | 2.02× | 32.2 | 33.1 | 65.1 |
| add-32 | 1.029 | 1.004 | 0.564 | 1.82× | 24.2 | 24.4 | 40.7 |

Median paired speedup over P4 was 1.08× with one worker and 2.16× with
three. Median parallel peak RSS was 2.12× P4.

## Why these changes?

* On the fixed 128-bit hybrid ALU, P4 spent 1.531 s sweeping the AIG.
  Random inputs rarely propagate a carry through many stages. Flipping
  individual inputs on uniform and opposite-half backgrounds reduced
  rejected SAT comparisons from 144 to 7. Both runs proved 128 merges.
  The sweep with only this change took 0.589 s. Rejections on the
  corresponding adder fell from 70 to 7. The pattern count is bounded,
  and unrelated circuits may pay for extra simulation without saving
  any SAT queries.
* Binary clauses accounted for 70,105,707 of 99,068,900 watch visits
  on that P4 ALU. Caching the two literal indices as an XOR in each
  binary watch avoids a clause lookup. With directed simulation enabled,
  two runs before and two after caching in A/B/B/A order took 1.75 and
  1.86 s versus 1.19 and 1.17 s in propagation. All 148 query outcomes,
  search counters and propagation counters matched after excluding
  durations. Each watch entry grows from one machine word to two.
* Ripple, prefix and hybrid use the same immutable elaboration and
  constraint text. Separate workers can build and map the candidates,
  then the caller checks equivalence and scores each in the original
  order. This preserves ties, the retry policy and diagnostic ordering.
  Parallelism increases peak memory because several designs and proof
  engines can coexist. Use `-jobs 1` for a serial run.

## Validation and reproduction

The [P4 suite](ADAPTIVE.md) was replayed at 32, 64, 128 and 256 bits.
All 40 rows matched after excluding wall time and peak RSS. This includes
mapped Verilog hashes, independent ABC proofs, simulation results,
OpenSTA delays, areas, architecture decisions and search statistics.
The paired study below 256 bits additionally checks identical serial
and parallel stdout and counts the final mapped proofs. It makes no
paired speed claim for 256 bits. The default parallel 256-bit ALU used
338 MiB peak RSS in the carry suite.

Use the P4 release executable built at `b43f46d` with the same toolchain
as the [archived P4 run](adaptive-reference.json). The harness checks the
binary hashes of both runs and the library digest.

```sh
cargo build --locked --release -p synth-rs-cli
python3 -B benchmarks/qor.py /path/to/Nangate.lib build/p5carry --sta /path/to/sta --jobs 4 --carry
python3 -B benchmarks/runtime.py /path/to/p4-synth-rs build/p5carry build/p5speed
python3 -B -m unittest discover -s benchmarks
```

For the fixed-flow diagnostics, run the hybrid script returned by
`qor.carry_flows()` with `--profile` in the generated `alu-128-hybrid`
directory. The intermediate build applies only the change to
`crates/passes/src/aig/sweep.rs` on P4. Count `M10_SWEEP` cones and
refinements, then sum the fourth field of `M10_PROP` in nanoseconds.
The paired wall-time runs disable profiling.

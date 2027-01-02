# R72 — GPU feasibility for two-leaf cut truth tables

**Defer R73.** Keep synthesis on the CPU. The RTX 2080 Ti never
beat the host control at any tested batch size, even before checking
returned values. Eliminating the entire cut enumeration stage would save
at most 0.032% of verified Ibex wall time on these runs. Revisit when a
profile identifies a substantial parallel stage and a device experiment
beats a tuned host implementation at real batch sizes with transfers and
verification included.

## Where the time goes

The [trace driver](trace.py) repeated the two [R69](../r69/README.md)
serial synthesis commands with the R71 optimizations and a new
`aig.cuts` span. All four exports and stdout including proof outcomes
matched the R69 reference hashes for each configuration.

| Verified Ibex top | Wall time | Full cut enumeration | Share | Ideal speedup ceiling |
|---|---:|---:|---:|---:|
| Default | 49.112 s | 15.451 ms | 0.03146% | 1.000315× |
| Instruction cache | 59.827 s | 17.184 ms | 0.02872% | 1.000287× |

One traced process per top. The ceiling is wall time divided by wall time
minus the entire cut span, including validation, leaf unions, pruning,
allocation and sorting. Only truth evaluation was offloaded in the probe.
Seven additional native `cuts 2` calls per graph took 14.90–16.12 ms and
16.90–17.94 ms respectively. The small ceiling holds across that range.
The much larger reverse cover selection and proof stages remain on the CPU.

## Candidate comparison

Work counts below use the verified AIGs. Traffic estimates count logical
payload bytes, excluding cache effects, graph indices and control metadata.

| Candidate | Default / cache work | Data movement and scheduling |
|---|---|---|
| [Bit-parallel simulation](../../crates/passes/src/aig/sweep.rs) | 2.74M / 3.06M word ANDs if sweep runs | One random and 64 directed words per node. Two 64-bit reads and one write per operation imply 62.8 / 70.1 MiB of value traffic. Independent words allow batching, with irregular fanin reads within each graph. Neither pinned Ibex command runs sweep. |
| [Cut truth tables](../../crates/passes/src/aig/cuts.rs) | 44,830 / 49,943 two-leaf merges | Two bytes in and two out per ready job, 179,320 / 199,772 bytes transferred. Fixed-width projection, complement and AND. Both mapping commands use k=2. Union and duplicate rejection stay on the CPU. |
| Levelized forward propagation | 42,182 / 47,098 AND nodes in 249 levels | Two scalar 64-bit arrivals and one result per node imply at least 0.97 / 1.08 MiB per pass. The widest levels have 2,952 / 2,935 nodes. Actual timing adds irregular slew, load and table accesses. R71 local edits touch only part of a graph. These Ibex commands have no internal timed search. |

We selected the operation present in both measured flows with a regular
payload and a direct CPU oracle. The other two rows are workload estimates.
The decision applies to this kernel, hardware and synthesis workload.

## Device measurements

The [workload extractor](workload.py) reconstructs the k=2 merges from
hash-checked AIG Verilog and consistently orders leaves by name. Native
Rust cut counts must agree. It gives the GPU every merge with its operands
already available in one optimistic batch. Actual cut enumeration must
respect dependencies between levels. Neither host control nor device
measurement includes Python extraction or discovery of ready jobs.

The [standalone probe](probe.cpp) uses a tuned single-thread C++ lookup table
on the same four-byte ready records as the [PTX kernel](merge.ptx) input
packer. The lookup is a microbenchmark control. The full-flow ceiling uses
Rust timing. A separate scalar oracle checks each assignment, including
all 1,296 valid operand combinations. The timed verification recomputes
every answer on the CPU and compares it with the returned vector. No
device result enters the compiler or its proof path.

| Median warm time (µs) | Default | Cache |
|---|---:|---:|
| Host control | 34.9 | 39.0 |
| Pack | 14.2 | 16.0 |
| Upload | 7.1 | 9.7 |
| Launch | 3.8 | 3.9 |
| Synchronize including execution | 56.0 | 57.9 |
| Download | 61.5 | 59.9 |
| CPU verification | 38.8 | 43.3 |
| GPU route before verification | 148.0 | 148.7 |
| **GPU route including verification** | **189.3** | **192.4** |

Each total is the median of per-run sums over 21 warm repetitions.
Host timers measure synchronous driver calls and the wait for completion.
The driver may defer work between calls. Fresh-process initialization,
module loading and allocation took 309 / 390 ms plus 2.64 / 2.22 ms for
the first checked batch. The driver JIT cache was left enabled. Two fixed
device arrays occupied 4 MiB at peak, matching the change in reported free
memory after context creation. This excludes driver and context overhead.

**No observed crossover.** Tested 1, 32, 256, 1,024, 4,096, 16,384, the
whole graph, 65,536, 262,144 and 1,048,576 jobs. Smaller batches use prefixes,
larger ones repeat the graph. At the largest size the default workload took
849 µs on CPU, 1,018 µs through download and 1,973 µs checked. Single-job
CPU measurements may round to zero at host clock resolution. These are
per-batch latency measurements with pageable memory and one stream.

## Reproduction

Base `52c07b84` plus workspace changes through R72. Ryzen 9 3900X, WSL2,
RTX 2080 Ti with 11 GiB, driver 560.94, Rust 1.101.0, slang v9.1 and
G++ 15.2. The [archive](samples.json.gz) contains timings in ns, hashes,
device information and host memory samples. The [summary](reference.json)
includes every measured batch size. CI checks the archive without CUDA.

```sh
export SLANG_PREFIX="$PWD/build/install"
cargo build --locked --release -p synth-rs-cli --features slang
python3 -B benchmarks/r72/check.py
python3 -B benchmarks/r72/report.py benchmarks/r72/samples.json.gz | diff -u benchmarks/r72/reference.json -
```

For fresh measurements use the R66 prerequisites, a new output directory,
a CUDA driver with PTX 6.4 and sm_75 support, GNU C++ and nvidia-smi.
The probe uses device zero. Supply `--driver DIR` for a different libcuda
link directory. No CUDA toolkit or Cargo dependency is required.

```sh
python3 -B benchmarks/r72/trace.py build/r72
python3 -B benchmarks/r72/measure.py build/r72
python3 -B benchmarks/r72/report.py build/r72/samples.json.gz
```

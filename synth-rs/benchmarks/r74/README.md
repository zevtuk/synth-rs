# R74 · Repeated builds and independent jobs

Keep cover reuse optional. [R72](../r72/README.md) identified initial gate
selection as a substantial part of Ibex mapping. Reusing those choices saved
15.35 seconds on an unchanged default Ibex build. A one-module edit still
cost a full rebuild. For small arithmetic designs the improvement came from
running independent builds concurrently.

## Using the cache

Run the same script twice with a trusted local directory, for example

```sh
target/release/synth-rs --cover-cache build/covers --trace -p "$script"
```

Only explicit `techmap` can reuse its initial cover. The CLI fingerprints
the executable and schema, commands through mapping (including frontend,
macros and parameters), source buffers, slang's resolved files and includes,
library, storage bindings, SDC, mapping settings, SAT limits and the physical
AIG. Even a comment change can cause a miss. Automatic architecture trials
and later timing and area decisions run fresh.

Each entry stores a pruning flag and an ordered sequence of target node,
polarity and candidate index. The reader bounds size by graph nodes, checks
SHA-256 over the key and payload, resolves current candidates and validates
dependencies, unique producers, roots and reachability. Missing or invalid
entries trigger normal selection. Successful mapping checks allow atomic
publication via a temporary sibling. Every build regenerates candidates
and runs the usual proofs. No proof result or exported netlist is cached.

Use `cover.cache.hit`, `cover.cache.miss` and `cover.cache.write_failed`
in the trace to diagnose reuse. Directory initialization errors stop the
command. A failed entry write leaves the verified result usable. The
checksum detects damage but provides no authentication. Manage disk space
manually by deleting old entries. There is no automatic eviction.

## Single-build latency

[One traced process per condition](latency.json) used the pinned R66
default Ibex top, slang, SG13G2 and two-leaf cuts. Cold means an empty
cover directory. Clean means caching disabled. OS caches were uncontrolled.
The edit changes the polarity of `core_sleep_o` in a private copy of
`ibex_top.sv`. Each group matched its clean build byte for byte across four
Verilog exports and stdout. The original group also matched R72. The
edited mapped export changed as expected.

| Build | Wall seconds | Selection seconds | Peak MiB | SAT queries |
|---|---:|---:|---:|---:|
| Clean | 47.963 | 15.468 | 723.8 | 26,997 |
| Cold | 48.143 | 15.691 | 720.6 | 26,997 |
| Warm | 32.618 | 0.036 | 723.8 | 26,997 |
| Edited with cache | 48.331 | 15.688 | 724.4 | 27,002 |
| Edited clean | 48.502 | 15.740 | 724.1 | 27,002 |

The 372,489-byte entry held 41,384 gates. The measured 1.47× warm speedup
is a single observation. Small cold and edit differences are inconclusive.

## Batch throughput

[Eleven rounds](throughput.json) each synthesize eight independent Nangate
adders and ALUs at widths 48, 40, 32 and 24 with timing and area recovery.
All 88 builds matched their respective clean mapped bytes, stdout and
query counts. Warm rows give medians over three rounds per worker count.
The memory column sums the largest individual child RSS peaks up to the
worker count and takes the maximum across rounds. It excludes the driver.

| Mode | Workers | Batch seconds | Designs/s | Child peak upper bound MiB |
|---|---:|---:|---:|---:|
| Clean | 1 | 6.083 | 1.315 | 39.7 |
| Cold | 1 | 6.304 | 1.269 | 38.8 |
| Warm | 1 | 6.075 | 1.317 | 39.8 |
| Warm | 2 | 3.160 | 2.532 | 74.7 |
| Warm | 4 | 1.874 | 4.268 | 137.0 |

For other batches supply a JSON array of objects with `cwd` relative to
the manifest and a CLI `script` per job. Use separate directories, fresh
local `write_verilog` filenames, mapped `equiv` and serial inner searches
(explicit `-jobs 1` for `synth_auto`). The runner preserves manifest order.

```sh
python3 -B benchmarks/r74/batch.py manifest.json build/my-batch \
  --jobs 4 --memory-mib 256 --reserve-mib 64 --cover-cache build/covers
```

Admission is limited by job count and whole per-child reservations fitting
in the shared budget. This estimate imposes no hard RSS cap. Calibrate
reservations for the workload. The 64 MiB arithmetic reservation would be
too small for Ibex. Concurrent Ibex throughput remains unmeasured.

## Reproduction

Linux, Python 3.10+, release Rust 1.101.0, slang v9.1, Ryzen 9 3900X
(12 cores, 24 threads), Ubuntu 26.04 on WSL2 with 15.6 GiB.
The timed build used base `52c07b84` with R66–R74 workspace changes.
Both raw files record executable SHA-256 and scripts. Measurements preceded
final validation changes for unused gates, regular files, area failures
and command context. Use the [R66 inputs](../r66/README.md) and pinned
[Nangate library](../QOR.md). Start with fresh output directories.

```sh
export SLANG_PREFIX="$PWD/build/install"
cargo build --locked --release -p synth-rs-cli --features slang
python3 -B benchmarks/r74/check.py --slang
python3 -B benchmarks/r74/latency.py build/r74/default
python3 -B benchmarks/r74/throughput.py build/r74/batch build/r66/cells.lib
python3 -B benchmarks/r74/report.py benchmarks/r74 | diff -u benchmarks/r74/reference.json -
```

The last command checks the archived samples. To summarize a new run,
place both generated JSON files in one directory and pass it to
`report.py`. CI checks the archive and exercises stale, corrupt and
malformed entries, dependency changes, proof exhaustion, competing
writers and memory pressure. Performance numbers are host observations.

The final release executable
`7f1b4827d3d8e68583041ca675dc71b47a54fddd93948c374fe7676f437e35af`
passed the focused regressions and a separate cold and warm Ibex replay.
Both replay builds matched the archived clean hashes and 26,997 queries.
The replay ran alongside workspace tests and is excluded from timings.

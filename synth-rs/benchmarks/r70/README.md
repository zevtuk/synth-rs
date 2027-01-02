# R70 — Ibex data and gated clock distribution

The opt-in [repair](repair.py) runs on the pinned R64 hierarchical export.
It leaves the Rust CLI and default mapping unchanged. Both assemblies use
the same typical SG13G2 corner, propagated clocks, 20 ns SDC and pin loads
as [R65](../r65/README.md). No placement, routing or wire delay is modeled.

## Reproduce from the Cargo workspace

Use the [R64 prerequisites](../r64/README.md) and OpenSTA 3.2.0. Start with
fresh output directories. The first qualification repeats the logic and
storage checks. The second verifies and replays the repaired assemblies.

```sh
export SLANG_PREFIX="$PWD/build/install"
cargo build --locked --release -p synth-rs-cli --features slang
python3 -B benchmarks/r64/qualify.py --out build/r70-base
python3 -B benchmarks/r70/qualify_trees.py --input build/r70-base
python3 -B benchmarks/r70/test_repair.py
```

The [runner](qualify_trees.py) also accepts existing verified R64 assemblies
(default input `build/r64`). Each successful `build/r70/<config>` contains
the repaired `assembly`, both sets of OpenSTA reports and `result.json`.
Use `--top-config default` or `--top-config icache` to run one case.
The [default](default.json) and [cache](icache.json) results include each
tree driver, maximum pin capacitance and slew, loads, rising clock network
latency bounds, all path groups including SRAMs, area, digests and stage times.

## Selection and checks

* Require the exact mapped SHA-256 in the [R67 samples](../r67/README.md).
  Among weighted bit-level setup endpoints launched by the generated clock,
  keep register outputs with over 16 external loads. Rank by peak loads on
  the path, then by mapped fanout and finally by unit ID. The winning paths
  both warn of 1,024 loads. The register itself drives 646 or 645 external
  inputs plus its local enable mux feedback. Keep that feedback direct.
* Sort instance pins and divide them evenly into groups of at most 16.
  Repeat upward to bound the root. Both designs need two non-inverting
  sg13g2_buf_1 stages on each distribution tree. Fanout 16 is a conservative
  design choice. Verify the actual Liberty limits of 0.3 pF and 2.5074 ns
  for both original drivers and every new driver. Reject new violating
  pin/check pairs anywhere in the design. Existing overloads on other nets
  remain in the reports.
* Check the PDK buffer function and positive polarity. Re-read the flattened
  Verilog, require exactly the planned buffer cells, connections and sinks,
  then contract those arcs in the audit copy. Compare every original cell,
  pin, constant and top port by a bijection of net IDs. Repeat R65 clock
  and coverage checks. The root, latch, held enable, AND and SRAM clocks
  remain intact. OpenSTA reads the uncontracted candidate.
* The structural identity check extends the R64 two-state proofs across
  the buffer insertion. It assumes the original reset and storage contracts.
  Replay directed traffic and seeds 45 and 1 against Verilator for each
  hierarchical and flat design, 768 cycles per trace and 464 observed bits
  per cycle. This cannot establish glitch freedom or physical clock skew.

## Measurement conditions

Base revision `52c07b84` with the R66–R70 workspace changes, slang v9.1,
release binary SHA-256 `5aacfd706259aa6423dd95c85f431f2bac438b651a23535ec413e099f0d4186a`.
Ryzen 9 3900X, 12 cores, 24 threads, WSL2, 15.6 GiB RAM, Yosys 1813f7b2b,
Icarus 14 development build and Verilator 5.055. Wall times are single
observations from verified R64 input through repaired export, excluding
initial synthesis. Use the network rows of OpenSTA's rising latency report
to avoid adding the generated clock source delay twice.

## Results

Values show baseline → repaired. All time quantities are in ns unless marked.

| Metric | Default | Instruction cache |
|---|---:|---:|
| Clock gate load (pF) | 6.8267 → 0.0221 | 8.0469 → 0.0245 |
| Clock gate slew | 27.4566 → 0.1007 | 32.3624 → 0.1102 |
| Data Q load (pF) | 2.2103 → 0.0104 | 2.1907 → 0.0104 |
| Data Q slew | 8.9204 → 0.0534 | 8.8418 → 0.0534 |
| Max rising network latency | 18.971 → 0.596 | 22.342 → 0.615 |
| Root setup slack | -31.741 → -6.694 | -38.921 → -7.689 |
| Gated setup slack | -21.194 → -16.074 | -21.136 → -16.186 |
| Root hold slack | 0.09 → 0.09 | 0.09 → 0.09 |
| Gated hold slack | -20.486 → -0.349 | -24.11 → -0.314 |
| Latch setup slack | -2.181 → 7.212 | -5.959 → 7.256 |
| Latch hold slack | 0.323 → 0.323 | 0.323 → 0.323 |
| Recovery slack | 17.867 → 17.867 | 17.867 → 17.867 |
| Removal slack | -20.944 → -0.473 | -24.677 → -0.492 |
| Negative reports | 5/8 → 4/8 | 29/56 → 16/56 |
| Electrical pin/check violations | 8484 → 5679 | 8409 → 5220 |
| Area (µm²) | 457286.86 → 458651.29 | 794302.67 → 795848.54 |
| Selection and rewrite (s) | 0.242 | 0.243 |
| Qualification including replay (s) | 57.593 | 73.749 |

**Decision.** Accept the two repairs for these pinned exports. The default
design adds 144 clock and 44 data buffers (+0.30% area). The cache design
adds 169 clock and 44 data buffers (+0.19%). Across all four trees, maximum
load is 0.055182 pF and maximum slew is 0.232230 ns. No new electrical
pin/check violations appeared. Both baseline summaries matched R65 exactly.

[Qualification output](qualification.txt) records the repeated bitblast,
AIG, cover, technology mapping, latch and SRAM proofs and all replay passes.
Both structural audits passed. Root and gated setup, gated hold and removal
remain negative. Each cache bank also fails address, data input and memory
enable setup. The overloaded baseline exceeds the characterized table range,
so the slack changes are exploratory. Keep this experiment opt-in.

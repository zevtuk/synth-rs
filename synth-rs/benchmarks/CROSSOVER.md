# P2 graph and mapper comparison

Does the area difference in [P1](COMPARE.md) follow the input graph or
the mapper? Run from the Cargo workspace with the P1 tools. Use a fresh
output directory. Add `--widths 32` for a smoke run.

```sh
cargo build --release --locked -p synth-rs-cli
python3 -B benchmarks/test_crossover.py
python3 -B benchmarks/crossover.py build/crossover
```

The [runner](crossover.py) uses the pinned PULP population count at four
widths. It produces two combinational AND-inverter graphs (AIGs) for each
width and maps each graph twice. The [reference report](crossover-reference.json)
contains the measurements, input and output hashes, proof recipes and tool
versions. The local run also keeps commands, graphs, logs and netlists. The recorded
revision identifies the base checkout with local changes. The CLI hash
identifies the executable. Two runs produced identical mapped Verilog
hashes for all 16 graph and mapper combinations across the four widths.

| Path | Graph | Mapper |
|---|---|---|
| A | synth-rs after sweep | synth-rs, four-input cuts |
| B | Same as A | ABC `map -a` |
| C | Yosys `synth -noabc` | synth-rs, four-input cuts |
| D | Same as C | ABC `map -a` |

## Controls

- Normalize both exports with Yosys `aigmap; opt_merge; clean`. Without
  merging, the 32-bit Yosys graph had 257 AND nodes and ABC reduced it to
  201 on import. Both mappers now start with 201. P2 uses a single area
  mapping step, unlike P1's complete Yosys synthesis script.
- Use the same 14 single-output combinational cells for both mappers.
  Remove the half-adder and sequential cells from the educational Liberty
  file. ABC must report zero skipped cells. Both flows use unconstrained
  area mapping. Internal search algorithms and cut budgets differ.
- Export binary AIGER for ABC and render the corresponding ASCII AIGER
  as explicit ANDs and complemented edges for synth-rs. Capture each
  mapper input again immediately before mapping. Check the named bit
  positions and compare a structural digest over all nodes and ordered
  output literals. The digest ignores node numbering and AND operand
  order. It retains topology, sharing and edge polarity. Reject duplicate
  nodes, graph mismatches and changes to AND count, depth or polarity count.
- Run the original native graph directly through the same library as an
  additional control. This quantifies sensitivity to node renumbering and
  reconstruction. Equivalent graph structure permits different traversal
  orders and therefore different choices during mapping.
- Require P1's formal check for each result, selected by **graph producer**,
  and Icarus simulations of both source and mapped designs against
  `$countones`. The C and D miters share Yosys arithmetic lowering with
  the generator. The independent simulation samples cannot rule out every
  shared error. Measure the emitted netlists with the P1 evaluator.
- The report records command wall time, including Rust import, validation
  and internal proofs or ABC import and mapping. Wrapper assembly, common
  measurement and external verification run separately. These times do
  not isolate mapper CPU costs.

## Findings

Each cell below gives educational area / mapped cell levels. Lower values
are preferable for both metrics. Cell levels are a structural proxy only.

| Width | A | B | C | D | Direct native control |
|---:|---:|---:|---:|---:|---:|
| 32 | 232.75 / 14 | 229.25 / 15 | 205 / 29 | 200.25 / 21 | 232.75 / 14 |
| 64 | 501 / 17 | 488.5 / 19 | 445 / 38 | 434.5 / 26 | 498 / 18 |
| 128 | 1,052.5 / 21 | 1,022.25 / 23 | 924 / 47 | 897.75 / 29 | 1,038.75 / 22 |
| 256 | 2,150.5 / 24 | 2,086.25 / 27 | 1,885.75 / 51 | 1,829 / 36 | 2,131.25 / 26 |

For each width compare A−C and B−D to isolate graph changes, and A−B
and C−D to isolate mapper changes. The interaction is (A−B)−(C−D).
At 256 bits the graph differences are 264.75 and 257.25 area units.
The mapper differences are 64.25 and 56.75. The interaction is 7.5.
Using the direct native control in place of A still gives a larger graph
difference (245.5) than mapper difference (45).

The 256-bit native graph contains 2,735 ANDs at depth 39, versus 1,840
at depth 56 for Yosys. The native graph has 622 structural XOR/XNOR
patterns versus 526. The count recognizes pairs of ANDs with complementary
fanins joined by an AND with both inputs inverted. It misses alternative
Boolean decompositions. C maps to only 301 XOR/XNOR cells but costs more
area and has greater depth than D with 526. Optimizing the XOR count in
isolation would reward the wrong result.

Graph generation is the larger area opportunity across all four widths.
The comparison includes arithmetic lowering and Boolean optimization and
cannot separate their contributions. A useful next experiment is to vary
only the popcount reduction strategy, keep both mapping recipes fixed,
and report the area and depth trade-off against the direct native control.
These measurements establish neither physical delay nor general superiority
on unrelated designs.

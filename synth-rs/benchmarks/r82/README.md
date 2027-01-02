# R82 · Early path ranking beyond Ibex

[Recall and rank errors](table.md) · [Frozen parameters](model.json) · [FIFO observations](fifo.json.gz) · [Cost samples](cost.json)

## Decision

**Keep the R67 predictor advisory. Neither adjustment recovered a missed
bit-level top-20 endpoint in the tested groups.** The linear fanout penalty
lost all 14 ICache gated hold hits in each view. The threshold penalty
preserved the weighted hit sets. Neither changes the CLI, proof budget,
mapping order or timing constraints.

| Typical open | Weighted bit | Fanout | Overload | CTS |
|---|---:|---:|---:|---:|
| Ibex default, four groups | 14/80 | 14/80 | 14/80 | 53/80 |
| Ibex ICache, four groups | 25/80 | 11/80 | 25/80 | 56/80 |
| PULP FIFO, two groups | 0/40 | 0/40 | 0/40 | 1/40 |

For ICache gated setup the two adjusted rankings retained the original
0/20, while CTS found 17/20. On the unrelated FIFO even CTS missed all
20 setup endpoints. The top 20 routed FIFO setup pins spanned just
15.4 ps. They came from 256 register inputs with identical bit scores and
peak loads. The worst hold pins shared their features with 235 others.
All reference pins joined successfully. A deterministic tie-break cannot
supply the missing physical information.

Use early reports to identify groups of risky paths. Inspect the entire
tied group before pruning optimization candidates. Recheck with actual
constraints and extracted parasitics. A promising follow-up is to
distinguish IO delays, launch clock skew and physical load distribution
inside a group before retuning scalar weights.

## Design of the experiment

Use only the [R67 reports](../r67/README.md) and [R79 nominal extracted
timing](../r79/README.md) for the original Ibex pair. The R80 assemblies
changed endpoint identities. The development sample is default Ibex,
typical corner, test enable open. ICache is a related check. No FIFO
endpoint, timing value or physical result enters parameter selection.

R67 already charges a logarithmic load cost on each path. This experiment
reranks its reported path for each endpoint, without rerunning propagation
or choosing a different path. Let S be its weighted score and F the largest
load count on that path. Compute `8*S + w*max(0, F-T)`. Larger values
rank first for setup and smaller values first for hold. Break ties by the
stable endpoint ID. The fanout variant uses T = 0. The overload variant
uses T = 75, an approximate 0.30 pF limit divided by 4 fF per load.
For context the typical SG13G2 buf_4 input is about 3.7 fF. This proxy
ignores wire length and actual sink type. A word load may represent a bus.

Fit one positive weight per variant from 1, 2, 4, 8, 16, 32 and 64.
Maximize total bit-level hits over four groups of 20, breaking ties by
lower average group rank error and then smaller weight. Both variants
selected 1. The unmodified weighted ranking is the separate control.
The model and training data hashes were frozen before building the FIFO.

## Independent workload and checks

The [R25 archive](../r25/manifest.json) supplies PULP Common Cells at
`1adcbe9310df0486372aece00843cb9bb19e2278`. Synthesize cc_fifo directly
with its default 8 entries of 32 bits, 266 state bits, 38 output bits and
one rising clock. Enable the same synthesis macros as R25. This larger
configuration shares no Ibex RTL. It tests one regular control and
storage structure. It gives no independent gated-clock or SRAM result.

Use the [R80 release executable](../r80/README.md) with slang, SG13G2
and two-leaf mapping. Check active mapped equivalence and identical
mapped bytes and proof logs with and without reports. Re-read the
flattened, post-CTS and routed netlists in Yosys. Verify pin partitions
after contracting physical clock buffers and accounting for dummy loads.
Verilator on source and Icarus on each structural export check 1,024
cycles against a queue including clear, flush and simultaneous transfers.
Data is checked only while nonempty.

Use [R79's pinned PDK](../r79/pdk.json), 500 µm square die, 20 µm core
margin, 0.54 placement density and the [20 ns constraints](fifo.sdc).
Run OpenSTA with placement RC after CTS and nominal OpenRCX extraction
after detailed routing. OpenROAD 27Q1-36-g7327163d41 extracted 8,073
nets. All signal nets routed with zero final router violations. Both STA
runs reported seven unannotated dummy outputs and none on the selected
paths. At 20 ns the worst routed setup slack was −7.370 ns and hold
slack was +0.085 ns. The FIFO uses typical 1.20 V, 25 °C only.
The initial four-iteration route had three Metal2 spacing reports. Keep
the same placement and global routing database and allow up to twelve
repair iterations before measuring the holdout. These experiments cannot
establish signoff timing.

## Reading the results

Within each check, merge port and internal groups according to the SDC
before ranking. Match DFF instance numbers through the R67 state IDs.
The standalone FIFO omits the Ibex partition prefix. Compare CTS pins
directly with routed pin names. Use 20 distinct routed endpoints as
the denominator even if an identity is missing. Rank error is the mean
absolute position difference over matched pins. The recovered and lost
columns compare sets of hits, so an unchanged count can expose churn.
The JSON option includes IDs for every gain, loss and miss.

CLI times cover the report commands in five verified processes per design.
The Ibex samples are the archived R67 runs. The FIFO has one extra
report-free control. The Python replay measures parsing and sorting
separately in eleven rounds after a warm-up, alternating model order.
Parsing includes R67 validation and peak extraction. Sorting uses
already parsed rows. The FIFO STA cost is the median of three separate
processes per checkpoint and excludes physical implementation. These
different scopes do not give an end-to-end synthesis speedup.

## Reproduction

Use Python 3.10+ from the Rust workspace for the offline checks.

```sh
python3 -B benchmarks/r82/model.py | diff -u benchmarks/r82/model.json -
python3 -B benchmarks/r82/test_ranking.py
python3 -B benchmarks/r82/evaluate.py | diff -u benchmarks/r82/table.md -
python3 -B benchmarks/r82/evaluate.py --json
```

For a new experiment use the [R81 tool setup](../r81/README.md), GNU
time, Verilator, Icarus and a release CLI with slang. Use fresh output
directories and the flat PDK directory from R79 or R81. Save previous
observations before regenerating the tracked files.

```sh
set -e
python3 -B benchmarks/r82/prepare.py build/r82-new/fifo
python3 -B benchmarks/r82/physical.py build/r82-new build/r79/pdk
python3 -B benchmarks/r82/observe.py build/r82-new/fifo benchmarks/r82/fifo.json.gz
python3 -B benchmarks/r82/evaluate.py --measure > benchmarks/r82/cost.json
python3 -B benchmarks/r82/evaluate.py > benchmarks/r82/table.md
```

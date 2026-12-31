# R64 — IHP SG13G2 mapping

The [target builder](sg13g2.py) projects the typical 1.20 V, 25 °C
Liberty files from [IHP Open PDK revision e73adb4](https://github.com/IHP-GmbH/IHP-Open-PDK/tree/e73adb4045731ddec21634146d536380057f6a26/ihp-sg13g2/libs.ref)
into the supported logic and [storage contracts](../../../docs/synth-rs/IR_SPEC.md#r63-storage-cell-binding).
The offline [archive](sg13g2.zip) contains original IHP Liberty and Verilog
sources, UDP definitions and their Apache 2.0 license. The builder checks
its SHA-256 before use. To reproduce it, run
`python3 -B benchmarks/r64/pin.py /path/to/IHP-Open-PDK` at the pinned revision.

## Run from the Cargo workspace

After the release build with slang, use Python 3.10+, Icarus, Verilator,
Make, a C++ compiler and Yosys. The native smoke test also works with a
native-only build.

```sh
python3 -B benchmarks/r64/check.py --frontend native
python3 -B benchmarks/r64/check.py --frontend slang
python3 -B benchmarks/r64/qualify.py --out build/r64
(cd build/r64/icache && iverilog -g2012 -DSYNTHESIS -s ibex_top -f flat.f -o top.vvp)
```

Use `--top-config default` or `--top-config icache` for one row. Existing
row directories are preserved. Each verified export contains the structural
bindings and logic (`mapped.f`), a flattened assembly (`flat.f`), zero-delay
simulation models, library inputs, licenses and a leaf inventory in
`area.json`. For downstream implementation, use `flat.v` with the original
PDK libraries. The simulation models contain behavioral primitives.

To map a separate design after building the CLI, generate the target once.

```sh
python3 -B benchmarks/r64/sg13g2.py build/ihp
target/release/synth-rs -p 'read_liberty build/ihp/sg13g2.lib; read_verilog crates/cli/tests/fixtures/sram.sv; synth -frontend native; bitblast; aig; techmap 2 -storage build/ihp/storage.cells; equiv; report_area; write_verilog build/ihp/bank.v'
```

Link `models.v` and `bindings.v` from the generated directory for simulation.

## What is mapped

* Ten combinational cells use the original pin names, functions and areas.
  Six rising-edge register configurations use `dfrbpq_1` or the asynchronous
  set input of `sdfbbp_1` with scan disabled. Unused resets are tied inactive.
  Enables add a `mux2_1` on D. The projection charges each constituent cell.
* A high latch uses `dlhq_1`. A low latch uses `dllrq_1` with reset inactive.
  The gated clock uses that low latch and `and2_1`. The PDK's `lgcp_1` has
  no held-Q output, which the R62 interface requires.
* Each 256×22 tag bank occupies a 256×32 macro with ten upper data and
  mask bits tied low. Each 256×64 line bank and the 512×16 test bank use
  their exact physical shapes. A request drives MEN, write drives WEN and
  an inverter drives REN from write to suppress write-through. Bit masks
  are active high. BIST is disabled and DLY is tied high. The full macro
  and inverter areas are included.
* Storage timing fields summarize the largest rise/fall and setup/hold
  samples in each cell's Liberty tables, floored at zero and converted
  from ns to ps. Gate delay includes the AND. SRAM setup includes the
  read-enable inverter. The logic projection is area-only.

## Ibex results and scope

| Configuration | Mapped logic instances | Flattened PDK instances | SRAM macros | Cell and macro area (µm²) |
| --- | ---: | ---: | ---: | ---: |
| Default | 43,517 | 45,487 | 0 | 457,286.8608 |
| ICache | 47,059 | 49,427 | 4 | 794,302.6688 |

The [runner](qualify.py) requires the R31 logic proofs, R61 bank proofs
and R62 gate proof under the [Ibex startup contract](../r31/README.md#proof-boundary).
Yosys flattens the bindings without remapping the design. The audit rejects
unknown leaf types and recomputes total area directly from the original
Liberty files. No placement, routing, clock-tree, additional tie buffers,
physical verification or signoff timing is included.

The R63 cell contracts are trusted at the SAT boundary. Independent simulation
checks the actual connections and PDK behavior. For Icarus, the builder removes
standard-cell specify blocks and connects delayed timing-check outputs to
their input signals. It keeps the original UDP logic and uses the SRAM
FUNCTIONAL branch. The testbench matches Verilator startup by briefly
asserting the otherwise inactive reset of unreset flops and depositing
zero into the simulated banks. These operations are confined to the testbench.

Both structural and flattened exports replay the upstream directed program
and seeds 45 and 1, checking 464 output bits for each of 768 cycles. The
[focused tests](check.py) also exercise latch polarity, gate hold, register
enable and asynchronous controls, masked writes, idle hold, and all
512 addresses of the smaller bank.

Use the saved netlists with [R65 OpenSTA](../r65/README.md) to check
generated clocks, register and latch paths, and SRAM timing.

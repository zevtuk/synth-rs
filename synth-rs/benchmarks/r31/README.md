# R31 Ibex synthesis baseline

**Full-core synthesis is blocked.** Verilator can elaborate the default
`ibex_core` configuration. R32 handles the inactive controller guard.
The slang frontend now stops at the `inside` membership test in
[ibex_if_stage.sv](https://github.com/lowRISC/ibex/blob/35c95d7a1324bcb6cd0a89c4276949301e8b4823/rtl/ibex_if_stage.sv#L874).
This run covers the core module with its external register-file interface.
It makes no claim about `ibex_top`, instruction retirement or ISA compliance.

Run from the Cargo workspace with the R26 slang build, Verilator 5,
a C++ compiler, Make, Icarus Verilog and Python 3.10 or later.

```sh
export SLANG_PREFIX="$PWD/build/install"
cargo build --release --locked -p synth-rs-cli --features slang
python3 -B benchmarks/r31/run.py
```

## Inputs

The [archive](sources.zip) contains 37 unmodified files from the same
[Ibex revision as R25](https://github.com/lowRISC/ibex/tree/35c95d7a1324bcb6cd0a89c4276949301e8b4823),
including the vendored primitive dependencies, Apache-2.0 license, NOTICE
and CREDITS.md. The runner checks the inventory and every SHA-256 in the
[manifest](manifest.json) before copying files by basename into a temporary
directory. It needs no network. To regenerate the subset, unpack the pinned
revision and run `python3 -B benchmarks/r31/pin.py /path/to/ibex`.

All runs define `SYNTHESIS`, include the extraction directory and use
upstream parameter defaults. The core uses the manifest source order.
Individual blocks use `ibex_pkg.sv`, `ibex_cheriot_pkg.sv` and the named
module. Verilator lint warnings are visible and nonfatal. Lint errors fail
the run. Verilator 5.055 reported three UNOPTFLAT warnings on the core.

## Successful block checks

| Default module | Ports | Register bits | Mapped instances |
| --- | ---: | ---: | ---: |
| ibex_csr | 6 | 32 | 34 |
| ibex_wb_stage | 40 | 0 | 381 |
| ibex_decoder | 65 | 0 | 2,227 |
| ibex_compressed_decoder | 11 | 13 | 5,573 |

The CSR has active-low asynchronous reset and rising-edge writes.
`WritebackStage` defaults to zero, so the writeback block is combinational.
Each block must return UNSAT at bitblast, AIG construction, cover and
mapping with two-input cuts, default SAT limits and the R30 extended
library. These proofs compare synthesis stages starting at word RTL.

A separate test compares every output of the original SystemVerilog in
Verilator to word, bit and mapped Verilog in Icarus. Each block receives
512 vectors. Inputs up to nine bits are exhaustive. Wider inputs start
with all zeroes and all ones followed by 510 deterministic pseudorandom
inputs. The clocked benches sample after each
rising edge. These samples exercise port combinations independently of
instruction validity. They do not prove source-to-word equivalence.

## R32 controller guard

The [original controller block](https://github.com/lowRISC/ibex/blob/35c95d7a1324bcb6cd0a89c4276949301e8b4823/rtl/ibex_controller.sv#L207-L223)
has a translation guard inside nested preprocessor conditionals. With
`SYNTHESIS` defined, the [reduced guard](guard.sv) passes all four proofs
and all 512 simulation samples as a direct connection. With the macro
absent, the active Synopsys marker still fails in the default profile.
The full core uses the same upstream files and options as R31.

Run the [directive tests](../../crates/slang-frontend/tests/directives.rs)
with `cargo test --locked -p slang-frontend --features slang --test directives`.
They cover nested branches, active hardware rejection, byte offsets,
header definitions and compilation unit boundaries.

## P0 compound subtraction

The pinned core and compressed decoder previously stopped at line 654
of the compressed decoder. Its three decrements update plain variables.
For an untimed blocking `-=` on a named integral variable, the slang
adapter reads that variable at the assignment site and preserves slang's
implicit conversions around the subtraction and its operands. Selected
targets remain unsupported because reevaluating a selector could change
the address. Other compound operators and timed writes remain rejected.

[Decrement](decrement.sv) exercises all 64 input combinations, including
zero wrapping to 31. [Subtract](subtract.sv) covers signed extension,
truncation and reads following blocking writes. Both use the same proof
and simulation checks as the upstream decoder. Negative tests live in
[compound.rs](../../crates/slang-frontend/tests/compound.rs).

## Expected synthesis failures

| Top | First reported location | Reduced fixture |
| --- | --- | --- |
| ibex_core | ibex_if_stage.sv:874 | [Membership](membership.sv) |
| ibex_branch_predict | ibex_branch_predict.sv:82 | [Unique case with variable items](unique_select.sv) |
| ibex_alu | ibex_alu.sv:79 | [Unique case](unique_select.sv) |
| ibex_fetch_fifo | ibex_fetch_fifo.sv:279 | [Disjoint generated writes to packed lanes](slice.sv) |

The [runner](run.py) requires the pinned location and diagnostic for each
upstream failure and the corresponding diagnostic on the small fixture.
The FIFO reports multiple drivers even though each generated process owns
a distinct lane in the reduction. A new error or unexpected success fails
CI. When a limitation is fixed, rerun the original design and promote the
case to a positive test or document and reduce the next blocker.

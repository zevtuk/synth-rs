# R25 external project qualification

The [source archive](sources.zip) contains unmodified RTL, include files and
both licenses. The [manifest](manifest.json) records the upstream path and
SHA-256 of each file. The integration harnesses and testbenches are local.
The [runner](../r26/run.py) checks every file before building in a fresh
directory. It needs no network access.

* [PULP Common Cells](https://github.com/pulp-platform/common_cells/tree/1adcbe9310df0486372aece00843cb9bb19e2278)
  supplies the package, Gray encoder, stream interface, filter and FIFO
  under SHL-0.51. See `LICENSE.cc` in the archive.
* [Ibex](https://github.com/lowRISC/ibex/tree/35c95d7a1324bcb6cd0a89c4276949301e8b4823)
  supplies the CSR performance counter under Apache-2.0. See `LICENSE.ibex`.

Run `python3 -B benchmarks/r26/run.py 25` after the release build with
slang enabled. All four configurations define `COMMON_CELLS_ASSERTS_OFF`
and `NO_SYNOPSYS_FF`, add the extraction root as the include directory
and use the default SystemVerilog 2017 synthesis mode. The stock assertions
and vendor hints are outside this run. The wrapper named by each top is
the final source after the listed files, whose extension is `.sv`.

| Top and configuration | Ordered upstream sources | Clock and startup | Source vectors |
|---|---|---|---:|
| [datapath](datapath.sv), Width = idx_width(16) | cc_pkg, cc_binary_to_gray | combinational | [16](tb_datapath.sv) |
| [interconnect_top](interconnect_top.sv), two one-bit streams | cc_stream_intf, cc_stream_filter | interface clock, no state | [32](tb_interconnect_top.sv) |
| [fifo](fifo.sv), Depth = 2, DataWidth = 4, FallThrough = 0 | cc_pkg, cc_fifo | rising edge, active-low async reset | [1,024](tb_fifo.sv) |
| [subsystem](subsystem.sv), CounterWidth = 4, ProvideValUpd = 0 | cc_stream_intf, ibex_counter | rising edge, active-low async counter reset, write both history rows before reading | [514](tb_subsystem.sv) |

The subsystem exercises the Ibex counter through a ready/valid CSR port
and a two-row snapshot memory. Full CPU execution, instruction retirement,
larger configurations and other macro settings remain unqualified.

## Results for sv2-1.0

All four passed independent source simulation in Verilator, word, bit and
mapped simulation in Icarus and bit-to-mapped SAT equivalence. Statistics
come from CLI `stat`, bitblast and techmap. Area uses the teaching
library's units. The proof relates implementations for arbitrary matched
state. RTL-to-hardware agreement is sampled by the indicated testbench.

| Top | Word cells | Bit cells | State bits | Mapped instances | Area |
|---|---:|---:|---:|---:|---:|
| datapath | 8 | 31 | 0 | 3 | 6 |
| interconnect_top | 27 | 27 | 0 | 3 | 2.75 |
| fifo | 117 | 4,659 | 12 | 70 | 151.5 |
| subsystem | 340 | 4,758 | 12 | 38 | 108 |

The [educational library](../../examples/techlib/educational.lib) lacks
a rising-edge enabled flop with active-low asynchronous clear. The FIFO
and its [reduction](enable.sv) must both fail with `E_MAP` on that target.
The runner then repeats the original FIFO build with the additive
[Liberty cell](extra.lib) and [Verilog model](extra.v). The other three
use the stock library. No changes to upstream RTL or reset semantics
are required.

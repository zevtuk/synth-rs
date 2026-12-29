# R30 processor and target qualification

Run from the Cargo workspace with the same slang build and Icarus Verilog
as the [release checks](../r26/README.md).

```sh
export SLANG_PREFIX="$PWD/build/install"
cargo build --release --locked -p synth-rs-cli --features slang
python3 -B benchmarks/r30/run.py
```

Use `registers`, `extended` or `compact` as the last argument to run one
group. The runner builds the libraries in a temporary directory. To inspect
them separately, run `python3 -B benchmarks/r30/targets.py build/r30`.

## Core contract

[rv32.sv](rv32.sv) is an original single-cycle core targeting the
[RV32I base integer ISA](https://docs.riscv.org/reference/isa/v20260120/unpriv/rv32.html).
It resets asynchronously to PC zero and 31 zeroed writable registers.
Reads of x0 return zero. The host supplies an instruction at PC and a
little-endian aligned word containing the byte at `addr`. Sample stores on
the rising edge using `wstrb` to select lanes of `wdata`. Both buses have
zero wait states and no outstanding transactions, so FENCE can retire
immediately. ECALL, EBREAK, unsupported instructions and misaligned accesses
or taken targets signal a host trap. The core holds PC, suppresses retirement
and issues no register write or memory request until the host intervenes.

[program.py](program.py) encodes a deterministic program and models its
effects directly from mnemonics. [tb.sv](tb.sv) replays the trace against
source, word, bit and mapped Verilog. It checks PC before and after the
edge, register writeback, load and store addresses, enabled store bytes,
traps and retirement. The 284 cycles include 277 retired instructions and
seven traps. Both outcomes of all six branch types, a backward loop, both
jump forms, subword accesses and a final store of every register are covered.

CI runs both targets with `techmap 2` and default SAT limits. To reproduce
the four-input results run `python3 -B benchmarks/r30/run.py --cut-size 4`.
Only the compact four-input run sets `sat_limits 4000000 200000 8000000`.
Its cover proof needed 3,862,459 decisions and 4,977,469 learned literals.
The runner requires UNSAT at bitblast, AIG construction, cover and mapping, including the
independent expansion of actual mapped pins. These checks compare outputs
and register boundaries for arbitrary binary inputs and state. The trace
checks specific architectural behavior. It does not certify ISA compliance,
privileged execution, interrupts, external memory timing or a third-party core.

The reference run produced 46,469 bit cells and 10,964 AIG AND nodes.
The mapper pruned its search for both targets.

| Target | Cut size | Mapped instances | Register bits | Area units |
| --- | ---: | ---: | ---: | ---: |
| Compact | 2 | 11,315 | 1,024 | 15,814.5 |
| Extended | 2 | 11,247 | 1,024 | 16,108.75 |
| Compact | 4 | 5,778 | 1,024 | 13,857.25 |
| Extended | 4 | 5,522 | 1,024 | 13,694 |

## Targets

[targets.py](targets.py) combines the teaching library, the R25 enabled
clear cell and [four register models](cells.v) with matching [Liberty](cells.lib).
DFFSN and DFFESN implement asynchronous active-low preset without and with
enable. NSDFFES and NSDFFER implement falling-edge enabled registers with
synchronous active-high set and reset. Both controls take priority over enable.

The extended library has 29 cells. Compact has 22 and omits AND3, AOI21,
OAI21, HA, XNOR2, NOR2 and OR2. Both are synthetic functional targets.
Their areas are teaching weights and carry no physical or timing claims.

For accumulator, ordering and bank, require the stock library to report
a missing DFF on both frontends. Then require mapped equivalence and the
original simulation checks for all 12 frontend, design and target combinations.
The frozen sv2-1.0 matrix continues to use the stock library.

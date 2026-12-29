# R28 RAM and startup qualification

[IR contract](../../../docs/synth-rs/IR_SPEC.md#r28-independent-memory-ports-and-domain-startup) · [Rust proofs](../../crates/rtl-lower/tests/domains.rs) · [Simulation runner](run.py)

Run from the Cargo workspace. The native build requires Rust, Icarus,
vvp and Python 3. Use the [slang installation](../../crates/slang-sys/README.md)
for the optional frontend.

```sh
cargo build --locked --release -p synth-rs-cli
cargo test --locked --release -p rtl-lower --test domains
python3 -B benchmarks/r28/run.py

export SLANG_PREFIX="$PWD/build/install"
cargo build --locked --release -p synth-rs-cli --features slang
python3 -B benchmarks/r28/run.py --slang
```

## Memory clocks and macro export

[dual.sv](dual.sv) uses one synchronous read and one enabled full-word
write. Direct, native and slang support separate positive-edge clocks for
the [M7 template](../../crates/elaborate/README.md#synchronous-arrays-m7).
The read output holds between read edges. A simultaneous write and read
of the same address returns the old word. There is no implicit initialization.

```sh
mkdir -p build
target/release/synth-rs -p 'read_verilog benchmarks/r28/dual.sv; synth -frontend native -top dual; write_verilog -ram build/dual_macro.sv'
iverilog -g2012 -s tb -o build/dual.vvp build/dual_macro.sv benchmarks/r28/ram4x8.sv benchmarks/r28/tb_dual.sv
vvp -N build/dual.vvp
```

The word-stage export instantiates one `SYNTH_RAM4X8_RF` with named
connections. Supply the [functional cell model](ram4x8.sv) for simulation.
Only a 4×8 wrapper qualifies for this option. Standard-cell mapping still
uses the register implementation. The model has no physical timing,
area, collision aperture or foundry characterization.

The lowering miter checks the source implementation against the memory
contract for arbitrary prior state. The Rust regression independently
checks the explicit four-register model against the same contract,
including its eight-bit output register. Swapping two row identities
or reversing the clock assignments must fail. The [testbench](tb_dual.sv)
initializes all rows by writes, then checks 512 events covering every
edge combination, both enable values and every address pair. It runs on
source, word, bit, standard-cell and macro netlists. The wrapper wiring
is checked by simulation. The CLI mapped SAT result covers the standard
cells.

IR 0.3 replaces the 0.2 memory field `clock` with `read_clock` and
`write_clock`. When migrating a shared-clock design, assign its old clock
ID to both fields. The shared envelope version also changes for bit, AIG
and mapped documents. Regenerate older artifacts before validation.

## Initialized state in multiple clock domains

```sh
target/release/synth-rs -p 'read_liberty examples/techlib/educational.lib; read_verilog benchmarks/r28/boot.sv; synth -frontend native -top boot -assume-domain ca ra high -assume-domain cb rb_n low; bitblast; aig; techmap; equiv'
```

In [boot.sv](boot.sv), **hold ra high and rb_n low until both ca and cb
have had a rising edge**. Ignore earlier outputs. Either clock may arrive
first, repeat or coincide with the other. After the boundary, each
register equals its declared reset value. Equal states under the same
subsequent inputs and clock events stay equal. The [structural check](../../crates/rtl-lower/src/domains.rs)
requires a matching constant synchronous reset on every register. It
rejects missing domains, duplicate clocks, contradictory polarities,
unreset state and unused declarations. The command requires initialized
state and a typed frontend. Use the existing single-reset proof separately
for guarded unreset payloads.

The [boot bench](tb_boot.sv) checks three startup orders and 32 subsequent
input and edge combinations per order. Rust tests cover all four initial
states and repeated edges before and after synchronous control lowering.
SAT checks arbitrary-state effective loads with unchanged register clocks
and edges. The emitted netlists retain the startup assumptions as comments.
Neither the startup proof nor the memory proof establishes physical CDC
safety. The single-clock trace checker retains its original scope.

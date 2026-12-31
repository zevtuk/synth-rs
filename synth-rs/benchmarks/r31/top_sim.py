"""Pinned ibex_top direct synthesis and simulation against upstream RTL."""
import re
import shutil
from pathlib import Path

from core_config import CoreConfig
from core_program import check_program, generate
from core_sim import (check_directed, check_icache, compare, initialize, packed, read_pins,
                      replay, replay_driver, unpack)


SAMPLES = 768
CONFIGS = {
    "default": CoreConfig((), 122, 2158, 336, samples=SAMPLES),
    "icache": CoreConfig((("ICache", 1),), 188, 2543, 639, samples=SAMPLES),
}


def interface(work):
    inputs, outputs = read_pins(work)
    if (len(inputs) + len(outputs), sum(inputs.values()), sum(outputs.values())) != (69, 514, 464):
        raise ValueError(("top interface", inputs, outputs))
    return inputs, outputs


# Internal source observations check program execution. They never drive the DUT.
MONITOR = {"rf_we_wb_o": 1, "rf_waddr_wb_o": 5, "rf_wdata_wb_ecc_o": 32,
           "irq_pending_o": 1, "ic_tag_req_o": 2, "ic_tag_write_o": 1,
           "ic_tag_addr_o": 8, "ic_tag_wdata_o": 22, "ic_tag_rdata_i": 44,
           "ic_data_req_o": 2, "ic_data_write_o": 1, "ic_data_addr_o": 8,
           "ic_data_rdata_i": 128}


def bench(inputs, outputs, cache, source):
    pins = {"clk_i": 1, **inputs, **outputs}
    declarations = "\n".join(f"logic [{bits-1}:0] {name};" for name, bits in pins.items())
    binding = f"#(.ICache(1'b{int(cache)}))" if source else ""
    return f"""module tb;
localparam integer SAMPLES = {SAMPLES};
{declarations}
ibex_top {binding} dut(.*);
wire [513:0] stimulus = {packed(inputs)};
wire [463:0] observed = {packed(outputs)};
task automatic drive_zero;
  {packed(inputs)} = '0;
endtask
"""


def compile_source(work, sources, run, inputs, outputs, cache):
    tb = bench(inputs, outputs, cache, True) + f"""
localparam integer MEM_BITS=32, RF_BITS=32, TAG_BITS=22, LINE_BITS=64;
localparam bit ICACHE={int(cache)}, TRIGGER=0, NO_M=0, SECURE_PREDICTOR=0, SECURE_TARGET=0;
logic gate_expected;
wire rf_we_wb_o = dut.rf_we_wb;
wire [4:0] rf_waddr_wb_o = dut.rf_waddr_wb;
wire [31:0] rf_wdata_wb_ecc_o = dut.rf_wdata_wb;
wire [{sum(MONITOR.values())-1}:0] monitor = {{
  rf_we_wb_o, rf_waddr_wb_o, rf_wdata_wb_ecc_o, dut.irq_pending,
  dut.ic_tag_req, dut.ic_tag_write, dut.ic_tag_addr, dut.ic_tag_wdata,
  dut.ic_tag_rdata[0], dut.ic_tag_rdata[1],
  dut.ic_data_req, dut.ic_data_write, dut.ic_data_addr,
  dut.ic_data_rdata[0], dut.ic_data_rdata[1]}};
"""
    driver = Path(__file__).with_name("core_driver.svh").read_text()
    (work / "tb.sv").write_text(tb + driver + "\nendmodule\n")
    run(work, "verilator", "--binary", "--timing", "-j", "2", "-DSYNTHESIS", "-DIBEX_TOP_TEST",
        "-I.", "-Wno-UNOPTFLAT", "--x-initial", "0", "--top-module", "tb", "--Mdir", "obj_top",
        *sources, "tb.sv")


def record(work, run, inputs, outputs, program, cache):
    if program:
        program.save(work)
    log = run(work, "./obj_top/Vtb", *(["+seeded"] if program else []))
    trace = re.findall(r"^MON (\w+)\nROW (\w+) (\w+)$", log, re.M)
    if len(trace) != SAMPLES:
        raise ValueError(log[-800:])
    decoded = [{**unpack(inputs, v), **unpack(outputs, y), **unpack(MONITOR, m)} for m, v, y in trace]
    if any(r["alert_minor_o"] or r["alert_major_internal_o"] or r["alert_major_bus_o"]
           for r in decoded if r["rst_ni"]):
        raise ValueError("unexpected top alert")
    if program:
        check_program(program, decoded)
        if cache:
            check_icache(decoded, program, external_key=False)
    else:
        check_directed(decoded)
        if not (decoded[386]["core_sleep_o"] and decoded[386]["test_en_i"]
                and decoded[435]["core_sleep_o"] and not decoded[437]["core_sleep_o"]):
            raise ValueError("missing clock stop, test override or timer wakeup")
    return [(v, y) for _, v, y in trace]


def compile_export(work, file, run, inputs, outputs, config, cache):
    init = initialize(work / file, config, "dut.__synth_logic")
    files = []
    if cache:
        # Match Verilator's startup deposits without adding reset logic.
        for bank in range(4):
            path = f"dut.__synth_sram{bank}"
            init += f"\n    {path}.q = '0;\n    for (int j=0;j<256;j++) {path}.mem[j] = '0;"
    if file == "core_mapped.sv":
        files.extend(["extended.v", "storage.v"])
    tb = bench(inputs, outputs, cache, False) + replay_driver(inputs, init)
    (work / "tb.sv").write_text(tb)
    run(work, "iverilog", "-g2012", "-gstrict-expr-width", "-DSYNTHESIS", "-s", "tb", "-o", "sim",
        file, *files, "tb.sv")


def simulate(work, sources, run, config, cache, seeds):
    inputs, outputs = interface(work)
    compile_source(work, sources, run, inputs, outputs, cache)
    traces = []
    for seed in seeds:
        label = "directed" if seed is None else f"seed={seed}"
        program = None if seed is None else generate(seed, config.samples, icache=cache)
        traces.append((label, record(work, run, inputs, outputs, program, cache)))
    for file in ("core.sv", "core_bits.sv", "core_aig.sv", "core_mapped.sv"):
        compile_export(work, file, run, inputs, outputs, config, cache)
        for label, rows in traces:
            compare(f"{file} {label}", outputs, rows, replay(work, run, rows))
            print("PASS ibex_top", file, label, config.samples, "cycles", sum(outputs.values()),
                  "output bits", flush=True)


def export_mapped(work, dest):
    """Keep the exact mapped assembly tested by Icarus."""
    dest.mkdir(parents=True, exist_ok=False)
    sources = ["extended.v", "storage.v", "core_mapped.sv"]
    support = ["extended.lib", "storage.cells", "LICENSE", "NOTICE", "CREDITS.md"]
    for path in sources + support:
        shutil.copyfile(work / path, dest / path)
    (dest / "mapped.f").write_text("\n".join(sources) + "\n")

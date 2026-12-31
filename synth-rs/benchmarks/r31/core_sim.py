"""Record source bus transactions and replay identical inputs on each export."""
from itertools import takewhile
from pathlib import Path
import re

from core_config import DEFAULT
from core_ecc import MEM_FAULTS, check_integrity
from core_program import SEEDS, check_program, generate


def read_pins(work):
    with (work / "core_mapped.sv").open() as f:
        header = "".join(takewhile(lambda line: ");" not in line, f))
    pins = re.findall(r"^  (input|output) wire (?:\[(\d+):0\] )?\\(\w+) ", header, re.M)
    inputs, outputs = {}, {}
    for direction, high, name in pins:
        if name != "clk_i":
            (inputs if direction == "input" else outputs)[name] = int(high or 0) + 1
    if len(inputs) + len(outputs) != len(pins) - 1:
        raise ValueError(pins)
    return inputs, outputs


def interface(work, config):
    inputs, outputs = read_pins(work)
    if (len(inputs) + len(outputs) != 60
            or sum(inputs.values()) != 475 + 2 * config.ecc_bits
            or sum(outputs.values()) != 467 + config.ecc_bits):
        raise ValueError((inputs, outputs))
    return inputs, outputs


def packed(pins):
    return "{" + ",".join(pins) + "}"


def bench(inputs, outputs, source, config):
    pins = {"clk_i": 1, **inputs, **outputs}
    declarations = [f"logic [{bits-1}:0] {name};" for name, bits in pins.items()]
    connections = []
    for name in pins:
        value = name
        if source and name in ("ic_tag_rdata_i", "ic_data_rdata_i"):
            # The two RAM ways are unpacked in the source and flattened on export.
            bits = pins[name]
            half = bits // 2
            value = f"'{{{name}[{bits-1}:{half}],{name}[{half-1}:0]}}"
        connections.append(f".{name}({value})")
    return f"""module tb;
localparam integer SAMPLES = {config.samples};
localparam integer MEM_BITS = {outputs["data_wdata_o"]};
localparam integer RF_BITS = {outputs["rf_wdata_wb_ecc_o"]};
localparam integer TAG_BITS = {outputs["ic_tag_wdata_o"]};
localparam integer LINE_BITS = {outputs["ic_data_wdata_o"]};
localparam bit SECURE_TARGET = {int(("SecureIbex", 1) in config.parameters and ("BranchTargetALU", 1) in config.parameters)};
localparam bit SECURE_PREDICTOR = {int(("SecureIbex", 1) in config.parameters and ("BranchPredictor", 1) in config.parameters)};
localparam bit ICACHE = {int(("ICache", 1) in config.parameters)};
localparam bit TRIGGER = {int(("DbgTriggerEn", 1) in config.parameters)};
localparam bit NO_M = {int(("RV32M", 0) in config.parameters)};
{chr(10).join(declarations)}
ibex_core{config.bindings() if source else ""} dut({','.join(connections)});
wire [{sum(inputs.values())-1}:0] stimulus = {packed(inputs)};
wire [{sum(outputs.values())-1}:0] observed = {packed(outputs)};
task automatic drive_zero;
  {packed(inputs)} = '0;
endtask
"""


def compile_source(work, sources, run, inputs, outputs, config):
    driver = Path(__file__).with_name("core_driver.svh").read_text()
    (work / "tb.sv").write_text(bench(inputs, outputs, True, config) + driver + "\nendmodule\n")
    run(work, "verilator", "--binary", "--timing", "-j", "2", "-DSYNTHESIS", "-I.",
        "-Wno-UNOPTFLAT", "--x-initial", "0", "--top-module", "tb", "--Mdir", "obj_core",
        *sources, "tb.sv")


def record(work, run, program, fault=None, config=DEFAULT):
    if program is not None:
        program.save(work)
    log = run(work, "./obj_core/Vtb", *(["+seeded"] if program else []),
              *(["+" + fault] if fault else []))
    rows = re.findall(r"^ROW ([0-9a-f]+) ([0-9a-f]+)$", log, re.M)
    if len(rows) != config.samples:
        raise ValueError(log[-1000:])
    return rows


def initialize(path, config, instance="dut"):
    # Verilator starts unreset state at zero. Deposit that same initial
    # value once in Icarus. Resettable state uses only the real reset pin.
    text = path.read_text()
    if path.name == "core_mapped.sv":
        names = [inst + ".Q" for inst in re.findall(r"^  \\DFFE? (\w+) ", text, re.M)]
        bits = len(names)
    else:
        widths = {name: int(high or 0) + 1 for high, name in
                  re.findall(r"^  reg (?:\[(\d+):0\] )?(\w+);", text, re.M)}
        names = re.findall(r"always @\(posedge \\(?:clk(?:_i)?|__synth_latch0_clk) \) begin\n    (?:if \(.*?\) )?(\w+) <=", text)
        bits = sum(widths[name] for name in names)
    if len(set(names)) != len(names) or bits != config.unreset:
        raise ValueError((path, "unreset bits", bits))
    return "\n".join(f"    {instance}.{name} = '0;" for name in names)


def replay_driver(inputs, init):
    return f"""
logic [{sum(inputs.values())-1}:0] vectors [0:SAMPLES-1];
initial begin
    $readmemh("core.hex", vectors);
    clk_i = 0;
    drive_zero();
    rst_ni = 1;
{init}
    #1;
    for (integer cycle=0; cycle<SAMPLES; cycle++) begin
        {packed(inputs)} = vectors[cycle];
        #3;
        $display("ROW %h", observed);
        clk_i = 1;
        #1;
        clk_i = 0;
        #1;
    end
    $finish;
end
endmodule
"""


def compile_export(work, file, run, inputs, outputs, config):
    tb = bench(inputs, outputs, False, config) + replay_driver(inputs, initialize(work / file, config))
    (work / "tb.sv").write_text(tb)
    models = ["extended.v"] if file == "core_mapped.sv" else []
    run(work, "iverilog", "-g2012", "-gstrict-expr-width", "-s", "tb", "-o", "sim", file, *models, "tb.sv")


def replay(work, run, rows):
    (work / "core.hex").write_text("".join(v + "\n" for v, _ in rows))
    return re.findall(r"^ROW (\w+)$", run(work, "vvp", "-N", "sim"), re.M)


def unpack(pins, text):
    value = int(text, 16)
    fields = {}
    for name, width in reversed(pins.items()):
        fields[name] = value & ((1 << width) - 1)
        value >>= width
    if value:
        raise ValueError(f"excess bits in trace {text}")
    return fields


def check_single_cycle(rows):
    # In the directed loop x2=3 immediately precedes mul x3,x1,x2.
    for cycle, (a, b) in enumerate(zip(rows, rows[1:])):
        if (a["rf_we_wb_o"] and a["rf_waddr_wb_o"] == 2 and a["rf_wdata_wb_ecc_o"] == 3
                and b["rf_we_wb_o"] and b["rf_waddr_wb_o"] == 3 and b["rf_wdata_wb_ecc_o"] == 21):
            print("PASS ibex_core adjacent operand and MUL writes", cycle, cycle + 1, flush=True)
            return
    raise ValueError("missing adjacent x2=3 and MUL x3=21 writes")


def check_trigger(rows):
    # DCSR cause is bits 8:6. The first halt is external, the second
    # must be a trigger at 0x100 before the instruction writes x16.
    events = []
    for row in rows:
        if not row["rf_we_wb_o"]:
            continue
        rd, value = row["rf_waddr_wb_o"], row["rf_wdata_wb_ecc_o"]
        if rd == 12:
            events.append(("cause", (value >> 6) & 7))
        elif rd == 13:
            events.append(("dpc", value))
        elif rd == 15:
            events.append(("resume", value))
        elif rd == 16:
            raise ValueError("breakpoint instruction wrote x16")
    if (len(events) != 5 or events[0] != ("cause", 3) or events[1][0] != "dpc"
            or events[2:] != [("resume", 1), ("cause", 2), ("dpc", 0x100)]):
        raise ValueError(("unexpected debug sequence", events))
    print("PASS ibex_core debug", events, flush=True)


def check_dummy(rows, seeded, writeback):
    enabled = False
    active = 0
    for cycle, row in enumerate(rows):
        if row["rf_we_wb_o"]:
            write = row["rf_waddr_wb_o"], row["rf_wdata_wb_ecc_o"]
            if write == (12, 0x3c):
                enabled = seeded
            elif write in ((13, 0), (13, 0x102)):
                enabled = False
        # With writeback the source monitor checks capture and hold on en_wb.
        if not writeback and row["dummy_instr_id_o"] != row["dummy_instr_wb_o"]:
            raise ValueError(f"cycle {cycle} inconsistent dummy markers")
        if row["dummy_instr_wb_o"]:
            if not enabled or (row["rf_we_wb_o"] and row["rf_waddr_wb_o"]):
                raise ValueError(f"cycle {cycle} unexpected dummy instruction or register write")
            active += 1
    if seeded and not active:
        raise ValueError("no dummy instructions observed")
    print("PASS ibex_core dummy cycles", active, flush=True)


def check_icache(rows, program, *, external_key=True):
    if external_key and not any(r["ic_scr_key_req_o"] and not r["ic_scr_key_valid_i"] for r in rows):
        raise ValueError("missing cache key request")
    writes = [r for r in rows if r["ic_tag_req_o"] and r["ic_tag_write_o"]]
    invalidated = [(r["ic_tag_addr_o"], r["ic_tag_req_o"], r["ic_tag_wdata_o"])
                   for r in writes[:256]]
    if invalidated != [(index, 3, 0) for index in range(256)]:
        raise ValueError("incomplete two-way cache invalidation")

    # The loop lies in the first 2 KiB, so its tag is zero plus the valid bit.
    index = program.words.index(0xfff70713) // 2
    line = program.words[2 * index] | program.words[2 * index + 1] << 32
    hits = 0
    for request, response in zip(rows, rows[1:]):
        if (request["ic_tag_addr_o"] != index or request["ic_tag_write_o"]
                or request["ic_data_addr_o"] != index or request["ic_data_write_o"]):
            continue
        for way in range(2):
            if not (request["ic_tag_req_o"] & request["ic_data_req_o"] & (1 << way)):
                continue
            tag = response["ic_tag_rdata_i"] >> (22 * (1 - way)) & 0x3fffff
            if tag == 1 << 21:
                data = response["ic_data_rdata_i"] >> (64 * (1 - way)) & ((1 << 64) - 1)
                if data != line:
                    raise ValueError("incorrect cache loop line")
                hits += 1
    if hits < 2:
        raise ValueError("no repeated cache hits on the loop")
    print("PASS ibex_core cache loop hits", hits, flush=True)


def coverage(inputs, outputs, rows, program, config, fault=None):
    # A matching trace with a stalled core or missing responses is a failure.
    decoded = [{**unpack(inputs, v), **unpack(outputs, y)} for v, y in rows]
    if config.ecc_bits or ("SecureIbex", 1) in config.parameters:
        check_integrity(decoded, config, fault)
    if ("DummyInstructions", 1) in config.parameters:
        check_dummy(decoded, program is not None, ("WritebackStage", 1) in config.parameters)
    if fault in MEM_FAULTS:
        return  # These programs park in the trap handler.
    if program is not None:
        if ("ICache", 1) in config.parameters:
            check_icache(decoded, program)
        check_program(program, decoded)
        return
    if ("RV32M", 3) in config.parameters:
        check_single_cycle(decoded)
    if ("DbgTriggerEn", 1) in config.parameters:
        check_trigger(decoded)
    check_directed(decoded)


def check_directed(decoded):
    fetches = [r["instr_addr_o"] for r in decoded if r["instr_gnt_i"]]
    writes = [(r["rf_waddr_wb_o"], r["rf_wdata_wb_ecc_o"]) for r in decoded if r["rf_we_wb_o"]]
    transfers = [r for r in decoded if r["data_gnt_i"]]
    stores = sum(r["data_we_o"] for r in transfers)
    loads = len(transfers) - stores
    expected = {(1, 7), (2, 3), (3, 21), (4, 21), (5, 28), (6, 7), (9, 1)}
    if not expected.issubset(writes) or any(reg == 7 for reg, _ in writes):
        raise ValueError(("unexpected program execution", writes))
    if fetches.count(0x80) != 3 or not {0x1c, 0x20, 0x1a110800}.issubset(fetches):
        raise ValueError(("missing boot, interrupt or debug fetch", fetches))
    if not any(r["irq_pending_o"] for r in decoded) or not stores or not loads:
        raise ValueError("missing timer, store or load activity")
    if any(r["data_addr_o"] or r["data_be_o"] != 15 or
           (r["data_we_o"] and r["data_wdata_o"] != 21) for r in transfers):
        raise ValueError("unexpected data transaction")
    for bus in ("instr", "data"):
        if not any(r["rst_ni"] and r[bus + "_req_o"] and not r[bus + "_gnt_i"] for r in decoded):
            raise ValueError(f"missing {bus} stall")
    print("PASS ibex_core source", len(fetches), "fetches", stores, "stores", loads, "loads",
          "timer handler and debug entry", flush=True)


def compare(file, outputs, rows, actual):
    if len(actual) != len(rows):
        raise ValueError(f"{file} returned {len(actual)} of {len(rows)} samples")
    for cycle, ((_, expected), value) in enumerate(zip(rows, actual)):
        if not re.fullmatch("[0-9a-f]+", value):
            raise ValueError(f"{file} cycle {cycle} unknown output {value}")
        if value != expected:
            left, right = unpack(outputs, expected), unpack(outputs, value)
            diff = [f"{p} source={left[p]:#x} actual={right[p]:#x}" for p in outputs if left[p] != right[p]]
            raise ValueError(f"{file} cycle {cycle} " + ", ".join(diff))


def simulate_core(work, sources, run, seeds=(None, *SEEDS), config=DEFAULT):
    inputs, outputs = interface(work, config)
    compile_source(work, sources, run, inputs, outputs, config)
    traces = []
    for seed in seeds:
        label = "directed" if seed is None else f"seed={seed}"
        print("RUN ibex_core", label, flush=True)
        program = None if seed is None else generate(
            seed, config.samples, rv32e=("RV32E", 1) in config.parameters,
            pmp=("PMPEnable", 1) in config.parameters, no_m=("RV32M", 0) in config.parameters,
            rv32b=dict(config.parameters).get("RV32B", 0),
            single_m=("RV32M", 3) in config.parameters, hpm=("MHPMCounterNum", 4) in config.parameters,
            dummy=("DummyInstructions", 1) in config.parameters,
            secure=("SecureIbex", 1) in config.parameters, icache=("ICache", 1) in config.parameters)
        faults = []
        if program is None:
            if ("MemECC", 1) in config.parameters:
                faults.extend(MEM_FAULTS)
            if ("RegFileECC", 1) in config.parameters:
                faults.append("rf")
            if ("SecureIbex", 1) in config.parameters and ("BranchPredictor", 1) in config.parameters:
                faults.append("jal")
        elif ("ICacheECC", 1) in config.parameters:
            faults.append("cache")
        for fault in [None, *faults]:
            rows = record(work, run, program, fault, config)
            coverage(inputs, outputs, rows, program, config, fault)
            traces.append((f"{label} {fault}" if fault else label, rows))

    # Compile each large export once. A fresh simulator process per trace
    # also resets registers that have no hardware reset.
    for file in ("core.sv", "core_bits.sv", "core_aig.sv", "core_mapped.sv"):
        compile_export(work, file, run, inputs, outputs, config)
        for label, rows in traces:
            compare(f"{file} {label}", outputs, rows, replay(work, run, rows))
            print("PASS ibex_core", file, label, config.samples, "cycles", sum(outputs.values()),
                  "output bits", flush=True)

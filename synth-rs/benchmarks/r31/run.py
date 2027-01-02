"""Offline Ibex qualification. Run after a release build with slang enabled."""
import argparse
import hashlib
import json
from pathlib import Path
from random import Random
import re
import shutil
import subprocess
import sys
from tempfile import TemporaryDirectory
from zipfile import ZipFile

import top_sim
from pin import HERE, REV
from core_config import CONFIGS, DEFAULT
from core_program import SEEDS
from core_sim import simulate_core

sys.path.insert(0, str(HERE.parent / "r30"))
from targets import build

CLI = HERE.parents[1] / "target/release/synth-rs"
PACKAGES = ["ibex_pkg.sv", "ibex_cheriot_pkg.sv"]
SAMPLES = 512
BLOCKERS = [
    ("ibex_core", "ibex_id_stage.sv:907:11", "replicated_decode", "E_UNSUPPORTED: qualified case has overlapping arms"),
    ("ibex_alu", "ibex_alu.sv:91:5", "unique_overlap", "E_UNSUPPORTED: qualified case has overlapping arms"),
]


def unpack(work, *, top=False):
    manifest = json.loads((HERE / "manifest.json").read_text())
    hashes = manifest["sha256"]
    if manifest["revision"] != REV:
        raise ValueError("revision changed")
    with ZipFile(HERE / "sources.zip") as archive:
        if sorted(archive.namelist()) != sorted(hashes):
            raise ValueError("archive inventory changed")
        for path, digest in hashes.items():
            data = archive.read(path)
            dest = work / Path(path).name
            if dest.exists() or hashlib.sha256(data).hexdigest() != digest:
                raise ValueError(path)
            dest.write_bytes(data)
    paths = manifest["sources"] + (manifest["top_sources"] if top else [])
    return [Path(path).name for path in paths]


def run(work, *cmd, expected=None):
    result = subprocess.run(cmd, cwd=work, text=True, capture_output=True, timeout=300)
    if expected:
        if result.returncode != 1 or not re.search(expected, result.stderr, re.M):
            raise RuntimeError((cmd, expected, result.returncode, result.stderr[-1500:]))
    elif result.returncode:
        raise RuntimeError((cmd, result.stdout[-1000:], result.stderr[-2000:]))
    if "--lint-only" in cmd and result.stderr:
        print(result.stderr, file=sys.stderr, end="")
    return result.stdout


def script(top, sources):
    reads = "".join(f"read_verilog {name}; " for name in sources)
    return reads + f"synth -frontend slang -D SYNTHESIS -I . -top {top}"


def baseline(work, sources):
    run(work, "verilator", "--lint-only", "-Wno-fatal", "-DSYNTHESIS", "-I.",
        "--top-module", "ibex_core", *sources)
    print("PASS ibex_core Verilator lint", flush=True)
    seen = set()
    for top, location, reduced, diagnostic in BLOCKERS:
        files = sources if top == "ibex_core" else [*PACKAGES, top + ".sv"]
        if top != "ibex_core":
            run(work, "verilator", "--lint-only", "-Wno-fatal", "-DSYNTHESIS", "-I.",
                "--top-module", top, *files)
        run(work, CLI, "-p", script(top, files),
            expected=rf"^error: {re.escape(location)}: {re.escape(diagnostic)}")
        if reduced not in seen:
            name = reduced + ".sv"
            (work / name).write_bytes((HERE / name).read_bytes())
            run(work, "verilator", "--lint-only", "-Wno-fatal", "-DSYNTHESIS",
                "--top-module", reduced, name)
            run(work, CLI, "-p", script(reduced, [name]),
                expected=rf"^error: {re.escape(name)}:\d+:\d+: {re.escape(diagnostic)}")
            seen.add(reduced)
        print("BLOCKED", top, location, diagnostic, "fixture", reduced, flush=True)


def logic_command(sources, config, top, library):
    return (f"read_liberty {library}.lib; " + script(top, sources) + config.options()
            + (" -case-reset rst_ni low" if config.case_reset else "")
            + "; stat; write_verilog core.sv"
            "; bitblast; stat; write_verilog core_bits.sv"
            "; aig; stat; write_verilog core_aig.sv; equiv"
            "; techmap 2" + (" -storage storage.cells" if top == "ibex_top" else "")
            + "; stat; write_verilog core_mapped.sv; equiv")


def qualify_logic(work, sources, config, *, top="ibex_core", ports=61, outputs=None, prefix="",
                  library="extended", storage_target=None):
    if outputs is None:
        outputs = 467 + config.ecc_bits
    cmd = logic_command(sources, config, top, library)
    log = run(work, CLI, "-p", cmd)
    if prefix and "storage: 1 transparent latches, 1 integrated clock gates." not in log:
        raise ValueError("missing integrated clock gate")
    if top == "ibex_top":
        gate = re.search(r"^latch: __synth_latch0_q width 1 control clk_i low integrated gate"
                         r"\. Step proof Equivalent \(UNSAT\)\n"
                         r"  SAT: sources 5 observables 6 variables [1-9]\d* clauses [1-9]\d*$", log, re.M)
        if not gate or log.count("latch: ") != 1:
            raise ValueError("missing or unexpected latch and clock gate proof")
        print("PASS ibex_top", gate[0], flush=True)
        banks = re.findall(r"^sram: (__synth_sram\d+) 256x(\d+) clock clk_i registered read, bit mask"
                           r"\. Step proof Equivalent \(UNSAT\)\n"
                           r"  SAT: sources 8 observables 2 variables [1-9]\d* clauses [1-9]\d*$", log, re.M)
        expected = [(f"__synth_sram{i}", str(w)) for i, w in enumerate((22, 64, 22, 64))]
        if banks != (expected if ("ICache", 1) in config.parameters else []) or len(banks) != log.count("sram: "):
            raise ValueError(("unexpected or unproved SRAM boundaries", banks))
        expected_cells = {"ICGQ": "1"}
        if banks:
            expected_cells.update(SRAM256X22="2", SRAM256X64="2")
        cells = re.findall(r"^storage cell: (\w+) count (\d+) ", log, re.M)
        area = 5805 if banks else 5
        if storage_target:
            expected_cells, area = storage_target
        report = re.search(rf"^storage map: instances {1+len(banks)} area ([\d.]+) total area ([\d.]+)$", log, re.M)
        if sorted(cells) != sorted(expected_cells.items()) or not report or abs(float(report[1]) - area) > 1e-6:
            raise ValueError(("unexpected storage mapping", cells, log[-1500:]))
        print("PASS ibex_top", report[0], flush=True)
        for name, width in banks:
            print("PASS ibex_top SRAM", name, f"256x{width}", "step proof Equivalent (UNSAT)", flush=True)
    stage = prefix + "if_stage_i."
    relation = (f"{stage}instr_valid_id_q => {stage}instr_rdata_id_o == "
                f"{stage}instr_rdata_alu_id_o (induction)")
    contract = "assume asynchronous reset rst_ni low before execution. Case invariants proved by induction: 1"
    stats = re.search(rf"^top: {top} +ports: {ports} +signals: \d+ +word cells: \d+ +dffs: {config.word_dffs}$", log, re.M)
    if (relation in log) != config.case_reset or not stats:
        raise ValueError(log[-3000:])

    def proof(stage):
        match = re.search(rf"^({stage} proof Equivalent \(UNSAT\))\n"
                          r"  partitions: (\d+) reused (\d+) shared SAT budget$", log, re.M)
        if not match or not 0 < int(match[3]) < int(match[2]):
            raise ValueError((stage, log[-3000:]))
        return match[1], match[2], match[3]

    bit = proof(rf"bitblast: .* registers {config.registers} .*")
    aig = proof(rf"aig: .* outputs {outputs} registers {config.registers} .*")
    cover = proof(r"cover: AIG nodes \d+ k 2 .*")
    mapped = proof(rf"techmap: library {library} instances \d+ bits \d+ registers {config.registers} area [\d.]+")
    for label, stage in [("AIG", aig), ("mapped", mapped)]:
        if proof(f"equiv: bitblast -> active {label}")[1:] != stage[1:]:
            raise ValueError(f"{label} recheck differs from construction proof")

    for file in ["core.sv", "core_bits.sv", "core_aig.sv", "core_mapped.sv"]:
        with (work / file).open() as f:
            header = f.readline().strip()
            if config.case_reset and header != "// " + contract:
                raise ValueError(f"lost reset qualification in {file}")
            if not config.case_reset and "assume asynchronous reset" in header:
                raise ValueError(f"unexpected reset qualification in {file}")
    mode = "reset-qualified" if config.case_reset else "unconditional"
    print("PASS", mode, "word synthesis", stats[0], flush=True)
    for name, count, reused in [bit, aig, cover, mapped]:
        print("PASS", top, name, "partitions", count, "reused", reused, flush=True)
    return log


def testbench(work, top, ports):
    # Bind by name to both implementations. Verilator checks the source
    # against the complete emitted interface, including packed widths.
    header = (work / "mapped.sv").read_text().split(");", 1)[0]
    pins = re.findall(r"^  (input|output) wire (?:\[(\d+):0\] )?\\(\w+) ", header, re.M)
    if len(pins) != ports:
        raise ValueError((top, pins))
    inputs, outputs, declarations, connections = [], [], [], []
    width = 0
    for direction, msb, name in pins:
        bits = int(msb or 0) + 1
        declarations.append(f"logic [{bits-1}:0] {name};")
        if direction == "output":
            outputs.append(name)
        elif name not in ("clk", "clk_i"):
            inputs.append(name)
            width += bits
        if name in ("instr_type_wb_i", "cheriot_enable_i"):
            kind = "wb_instr_type_e" if name == "instr_type_wb_i" else "ibex_mubi_t"
            connections.append(f"""
`ifdef SOURCE
.{name}(ibex_pkg::{kind}'({name}))
`else
.{name}({name})
`endif
""")
        else:
            connections.append(f".{name}({name})")
    rng = Random(31)
    vectors = [0, (1 << width)-1] + [rng.getrandbits(width) for _ in range(SAMPLES-2)]
    if width <= 9:
        # Exercise every input, including wraparound at zero for decrement.
        vectors = [i % (1 << width) for i in range(SAMPLES)]
    (work / "vectors.hex").write_text("".join(f"{v:x}\n" for v in vectors))
    clock = next((name for _, _, name in pins if name in ("clk_i", "clk")), None)
    pulse = f"#1; {clock} = 1; #1; {clock} = 0; #1;" if clock else "#1;"
    warmup = ""
    # Write every unreset register through its public interface before sampling.
    if top == "ibex_fetch_fifo":
        warmup = f"""
        {{{','.join(inputs)}}} = '0;
        clear_i = 1; {pulse}
        rst_ni = 1; clear_i = 0; in_valid_i = 1;
        for (integer lane=0; lane<3; lane++) begin
            in_rdata_i = lane + 1; {pulse}
        end"""
    elif top == "slice":
        warmup = f"en = '1; d = '0; {pulse}"

    (work / "tb.sv").write_text(f"""
module tb;
{chr(10).join(declarations)}
logic [{width-1}:0] vectors[0:{SAMPLES-1}];
{top} dut({','.join(connections)});
initial begin
    $readmemh("vectors.hex", vectors);
    {f"{clock} = 0;" if clock else ""}
    {warmup}
    for (integer i=0; i<{SAMPLES}; i++) begin
        {{{','.join(inputs)}}} = vectors[i];
        {pulse}
        $display("ROW %h", {{{','.join(outputs)}}});
    end
    $finish;
end
endmodule
""")


def qualify(work, top, ports, registers, dependencies=(), options=""):
    files = [*PACKAGES, *dependencies, top + ".sv"]
    cmd = ("read_liberty extended.lib; " + script(top, files) + options +
           "; write_verilog word.sv; bitblast; write_verilog bit.sv; aig; techmap 2; stat; write_verilog mapped.sv")
    log = run(work, CLI, "-p", cmd)
    for stage in ("bitblast", "aig", "cover", "techmap"):
        match = re.search(rf"^{stage}: .*proof Equivalent \(UNSAT\)", log, re.M)
        if not match or (stage != "cover" and f"registers {registers} " not in match[0]):
            raise ValueError(log)
    testbench(work, top, ports)
    obj = "obj_" + top
    run(work, "verilator", "--binary", "--timing", "-j", "2", "-DSYNTHESIS", "-DSOURCE",
        "-I.", "--top-module", "tb", "--Mdir", obj, *files, "tb.sv")
    expected = re.findall(r"^ROW (\w+)$", run(work, f"./{obj}/Vtb"), re.M)
    if len(expected) != SAMPLES or len(set(expected)) < 2:
        raise ValueError((top, len(expected)))
    for design in (["word.sv"], ["bit.sv"], ["mapped.sv", "extended.v"]):
        run(work, "iverilog", "-g2012", "-gstrict-expr-width", "-s", "tb", "-o", "sim", *design, "tb.sv")
        actual = re.findall(r"^ROW (\w+)$", run(work, "vvp", "-N", "sim"), re.M)
        for index, (a, b) in enumerate(zip(expected, actual, strict=True)):
            if a != b or not re.fullmatch("[0-9a-f]+", a):
                raise ValueError((top, design, index, a, b))
    print("PASS", top, SAMPLES, "source word bit mapped", match[0], flush=True)


def run_blocks(work):
    (work / "guard.sv").write_bytes((HERE / "guard.sv").read_bytes())
    run(work, CLI, "-p", "read_verilog guard.sv; synth -frontend slang -top guard",
        expected=r"^error: guard\.sv:3:1: E_UNSUPPORTED: unsupported synthesis directive")
    qualify(work, "guard", 2, 0)
    qualify(work, "replicated_decode", 5, 3, options=" -case-reset rst_n low")
    for top, ports in [("guarded_index", 2), ("guarded_case", 2),
                       ("unique_select", 4), ("membership", 2), ("ranges", 4),
                       ("decrement", 3), ("subtract", 6), ("compound", 14), ("spread", 2),
                       ("array_pattern", 5)]:
        name = top + ".sv"
        (work / name).write_bytes((HERE / name).read_bytes())
        qualify(work, top, ports, 0)
    for top, ports, registers in [("reset_lane", 5, 8), ("slice", 4, 2)]:
        name = top + ".sv"
        (work / name).write_bytes((HERE / name).read_bytes())
        qualify(work, top, ports, registers)
    qualify(work, "ibex_fetch_fifo", 15, 133)
    wrapper = "fifo_reset_all.sv"
    (work / wrapper).write_bytes((HERE / wrapper).read_bytes())
    qualify(work, "fifo_reset_all", 15, 133, ["ibex_fetch_fifo.sv"])
    qualify(work, "ibex_branch_predict", 7, 0)
    qualify(work, "ibex_compressed_decoder", 11, 13)
    for case in [("ibex_csr", 6, 32), ("ibex_wb_stage", 40, 0), ("ibex_decoder", 65, 0)]:
        qualify(work, *case)


def run_top(work, name, seeds, output):
    config = top_sim.CONFIGS[name]
    cache = ("ICache", 1) in config.parameters
    sources = unpack(work, top=True)
    print("RUN ibex_top", name, flush=True)
    build(work)
    for file in ("storage.cells", "storage.v"):
        shutil.copyfile(HERE.parents[1] / "examples/techlib" / file, work / file)
    qualify_logic(work, sources, config, top="ibex_top", ports=97 if cache else 73,
                  outputs=849 if cache else 465, prefix="u_ibex_core.")
    top_sim.simulate(work, sources, run, config, cache, seeds or (None, SEEDS[0], 1))
    if output:
        top_sim.export_mapped(work, output / name)
    print("PASS ibex_top configuration", name, flush=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--top-config", choices=top_sim.CONFIGS, action="append",
                      help="qualify ibex_top logic with inferred clock gate and SRAMs (repeatable)")
    mode.add_argument("--core-config", choices=CONFIGS, action="append",
                      help="run only the selected core configuration (repeatable)")
    mode.add_argument("--core-matrix", action="store_true",
                      help="include all core configurations")
    parser.add_argument("--core-seed", type=int, action="append",
                        help="select seeded simulations instead of the standard traces (repeatable)")
    parser.add_argument("--top-out", type=Path, help="save verified mapped assemblies in new per-config directories")
    args = parser.parse_args()
    if args.top_out and not args.top_config:
        parser.error("--top-out requires --top-config")
    if args.top_config:
        for name in args.top_config:
            if args.top_out and (args.top_out / name).exists():
                parser.error(f"output directory already exists: {args.top_out / name}")
            with TemporaryDirectory() as tmp:
                run_top(Path(tmp), name, args.core_seed, args.top_out)
        return
    names = list(CONFIGS) if args.core_matrix else args.core_config or ["default"]
    for name in names:
        config = CONFIGS[name]
        print("RUN ibex_core configuration", name, config.options(), flush=True)
        # Never let an earlier export or compiled model satisfy a later row.
        with TemporaryDirectory() as tmp:
            work = Path(tmp)
            sources = unpack(work)
            standard = config == DEFAULT and not args.core_config and not args.core_seed
            if standard:
                baseline(work, sources)
            build(work)
            qualify_logic(work, sources, config)
            seeds = (None, *SEEDS) if config == DEFAULT else (None, SEEDS[0])
            if ("ICacheECC", 1) in config.parameters:
                seeds += (1,)  # countdown in the low bank, opposite to seed 45
            simulate_core(work, sources, run, args.core_seed or seeds, config)
            print("PASS ibex_core configuration", name, flush=True)
            if standard:
                run_blocks(work)


if __name__ == "__main__":
    main()

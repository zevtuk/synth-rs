"""Offline Ibex qualification. Run after a release build with slang enabled."""
import hashlib
import json
from pathlib import Path
from random import Random
import re
import subprocess
import sys
from tempfile import TemporaryDirectory
from zipfile import ZipFile

from pin import HERE, REV

sys.path.insert(0, str(HERE.parent / "r30"))
from targets import build

CLI = HERE.parents[1] / "target/release/synth-rs"
PACKAGES = ["ibex_pkg.sv", "ibex_cheriot_pkg.sv"]
SAMPLES = 512
BLOCKERS = [
    ("ibex_core", "ibex_if_stage.sv:874:28", "membership", "E_UNSUPPORTED: expression Inside"),
    ("ibex_branch_predict", "ibex_branch_predict.sv:82:5", "unique_select", "E_UNSUPPORTED: case Unique"),
    ("ibex_alu", "ibex_alu.sv:79:5", "unique_select", "E_UNSUPPORTED: case Unique"),
    ("ibex_fetch_fifo", "ibex_fetch_fifo.sv:279:7", "slice", "E_MULTIDRIVER: cells"),
]


def unpack(work):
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
    return [Path(path).name for path in manifest["sources"]]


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
        elif name != "clk_i":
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
    clocked = "clk_i" in [name for _, _, name in pins]
    (work / "tb.sv").write_text(f"""
module tb;
{chr(10).join(declarations)}
logic [{width-1}:0] vectors[0:{SAMPLES-1}];
{top} dut({','.join(connections)});
initial begin
    $readmemh("vectors.hex", vectors);
    {"clk_i = 0;" if clocked else ""}
    for (integer i=0; i<{SAMPLES}; i++) begin
        {{{','.join(inputs)}}} = vectors[i];
        #1;
        {"clk_i = 1; #1; clk_i = 0; #1;" if clocked else ""}
        $display("ROW %h", {{{','.join(outputs)}}});
    end
    $finish;
end
endmodule
""")


def qualify(work, top, ports, registers):
    files = [*PACKAGES, top + ".sv"]
    cmd = ("read_liberty extended.lib; " + script(top, files) +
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


if __name__ == "__main__":
    with TemporaryDirectory() as tmp:
        work = Path(tmp)
        baseline(work, unpack(work))
        build(work)
        (work / "guard.sv").write_bytes((HERE / "guard.sv").read_bytes())
        run(work, CLI, "-p", "read_verilog guard.sv; synth -frontend slang -top guard",
            expected=r"^error: guard\.sv:3:1: E_UNSUPPORTED: unsupported synthesis directive")
        qualify(work, "guard", 2, 0)
        for top, ports in [("decrement", 3), ("subtract", 6)]:
            name = top + ".sv"
            (work / name).write_bytes((HERE / name).read_bytes())
            qualify(work, top, ports, 0)
        qualify(work, "ibex_compressed_decoder", 11, 13)
        for case in [("ibex_csr", 6, 32), ("ibex_wb_stage", 40, 0), ("ibex_decoder", 65, 0)]:
            qualify(work, *case)

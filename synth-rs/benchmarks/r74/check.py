"""Exercise persistent selection hints against fresh verified builds."""
import argparse
from concurrent.futures import ThreadPoolExecutor
from hashlib import sha256
from pathlib import Path
import shutil
import subprocess
import sys
from tempfile import TemporaryDirectory

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
CLI = ROOT/"target/release/synth-rs"
sys.path.insert(0, str(HERE.parent/"r66"))
from spans import parse
import batch

LIB = (ROOT/"examples/techlib/timed.lib").read_text()
SOURCE = """module leaf(input a,b,output z); assign z=a & b; endmodule
module m(input clk,a,b,c, output y);
wire z;
leaf u(.a(a),.b(b),.z(z));
assign y=z & c;
endmodule
"""
SDC = """create_clock -period 1 clk
set_input_delay -clock clk 0 a
set_input_delay -clock clk 0 b
set_input_delay -clock clk 0 c
set_output_delay -clock clk 0 y
set_load 0.01 y
"""
SCRIPT = ("read_liberty cells.lib; read_verilog design.sv; synth -top m; bitblast; aig; "
          "techmap 4 -sdc design.sdc; report_area; report_timing; equiv; write_verilog mapped.v")


def run(work, state, script=SCRIPT, cli=CLI):
    flags = ["--cover-cache", "cache"] if state else []
    out = work/"mapped.v"
    out.unlink(missing_ok=True)
    proc = subprocess.run([cli, *flags, "--trace", "-p", script], cwd=work, text=True,
                          capture_output=True, timeout=60)
    if state == "limit":
        if proc.returncode != 1 or "E_LIMIT" not in proc.stderr or out.exists():
            raise ValueError(proc.stderr[-700:])
        return
    if proc.returncode or "active mapped proof Equivalent (UNSAT)" not in proc.stdout:
        raise ValueError(proc.stderr[-700:] or proc.stdout[-400:])
    spans = parse(proc.stderr)
    markers = [s.name for s in spans if s.name.startswith("cover.cache.")]
    if markers != (["cover.cache."+state] if state else []):
        raise ValueError((markers, state, script))
    return proc.stdout, out.read_bytes(), sum(s.queries for s in spans)


def compare(work, script=SCRIPT, cli=CLI):
    clean = run(work, None, script, cli)
    for state in ("miss", "hit"):
        if run(work, state, script, cli) != clean:
            raise ValueError("proofs, endpoint timing, area or mapped bytes changed")
    return clean


def check(work, slang):
    rtl, lib, sdc = (work/name for name in ("design.sv", "cells.lib", "design.sdc"))
    rtl.write_text(SOURCE)
    lib.write_text(LIB)
    sdc.write_text(SDC)
    cache = work/"cache"
    original = compare(work)
    entry, = cache.glob("*.cover")
    good = entry.read_bytes()
    rtl.write_text(SOURCE.replace("a & b", "a | b"))
    if compare(work)[1] == original[1]:
        raise ValueError("one-module edit reused the old netlist")
    other, = set(cache.glob("*.cover")) - {entry}
    rtl.write_text(SOURCE)
    # Valid entry for another key, torn and flipped bytes, oversized data,
    # and internally invalid records with recomputed checksums.
    def signed(body):
        return body + sha256(bytes.fromhex(entry.stem)+body).digest()
    for bad in (other.read_bytes(), good[:-1], good[:-1]+bytes([good[-1]^1]), bytes(8192),
                signed(b"\x00"), signed(b"\x00"+bytes([255])*9), signed(good[:-32]*2)):
        entry.write_bytes(bad)
        if run(work, "miss") != original or entry.read_bytes() != good:
            raise ValueError("failed to repair damaged entry")
    for path, old, new in ((lib, LIB, LIB.replace("area : 1;", "area : 1.2;")),
                           (sdc, SDC, SDC.replace("period 1", "period 2"))):
        path.write_text(new)
        compare(work)
        path.write_text(old)
    compare(work, SCRIPT.replace("techmap 4", "techmap 3"))
    compare(work, SCRIPT.replace("synth -top", "synth -frontend native -top"))
    compare(work, SCRIPT.replace("techmap", "sat_limits 999999 100000 4000000; techmap"))
    compare(work, SCRIPT.replace("synth -top m; bitblast; aig", "synth_auto -top m -jobs 1"))
    files = set(cache.iterdir())
    run(work, "limit", SCRIPT.replace("techmap", "sat_limits 0 100 100; techmap"))
    if set(cache.iterdir()) != files:
        raise ValueError("published failed proof")
    # Linux accepts a trailing byte after the last ELF section.
    binary = work/"alternate-cli"
    shutil.copy2(CLI, binary)
    with binary.open("ab") as f:
        f.write(b"\0")
    compare(work, cli=binary)
    if slang:
        header = work/"fn.svh"
        header.write_text("assign y = a & b;\n")
        rtl.write_text('module m #(parameter int W=1)(input clk,a,b,c,output y);\n'
                       '`include "fn.svh"\nendmodule\n')
        script = SCRIPT.replace("synth -top", "synth -frontend slang -I . -D TAG=0 -P W=1 -top")
        compare(work, script)
        compare(work, script.replace("TAG=0", "TAG=1"))
        compare(work, script.replace("W=1", "W=2"))
        # A comment-only header edit leaves the mapped graph unchanged.
        header.write_text("// edit\nassign y = a & b;\n")
        compare(work, script)
        header.write_text("assign y = a | b;\n")
        compare(work, script)
    rtl.write_text(SOURCE)
    entry.unlink()
    # Race independent readers/writers on the same selection. Outputs are private.
    def concurrent(i):
        folder = work/str(i)
        folder.mkdir()
        for path in (rtl, lib, sdc):
            shutil.copyfile(path, folder/path.name)
        (folder/"cache").symlink_to(cache)
        proc = subprocess.run([CLI, "--cover-cache", "cache", "-p", SCRIPT], cwd=folder,
                              capture_output=True, text=True, check=True, timeout=60)
        return proc.stdout, (folder/"mapped.v").read_bytes()
    with ThreadPoolExecutor(max_workers=4) as pool:
        results = list(pool.map(concurrent, range(8)))
    if any(r != original[:2] for r in results) or list(cache.glob("*.tmp")):
        raise ValueError("concurrent publication failed")
    if run(work, "hit") != original:
        raise ValueError("concurrent cache state differs")


def check_batch(work):
    for invalid in ("techmap -jobs 2; write_verilog mapped.v",
                    "synth_auto; write_verilog mapped.v",
                    "write_verilog ../mapped.v", "write_verilog a; write_verilog a"):
        try:
            batch.outputs(invalid)
        except ValueError:
            continue
        raise ValueError(f"accepted {invalid}")
    cases = []
    for i in range(4):
        folder = work/f"job{i}"
        folder.mkdir()
        for name in ("design.sv", "cells.lib", "design.sdc"):
            shutil.copyfile(work/name, folder/name)
        cases.append(dict(cwd=folder, script=SCRIPT))
    for jobs, budget, admitted in [(1, 96, 1), (4, 48, 2), (4, 96, 4)]:
        result = batch.run(cases, work/f"batch-{admitted}", jobs, budget, 24, work/"cache")
        if (result["slots"] != admitted or any(r["cache"] != ["cover.cache.hit"]
               or r["hashes"] != result["results"][0]["hashes"] for r in result["results"])):
            raise ValueError("batch admission or outputs changed")
        for case in cases:
            (case["cwd"]/"mapped.v").unlink()


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--slang", action="store_true")
    args = parser.parse_args()
    with TemporaryDirectory() as tmp:
        check(Path(tmp).resolve(), args.slang)
        check_batch(Path(tmp).resolve())
    print("PASS cover reuse, dependency invalidation, corruption, proof limits and publication")

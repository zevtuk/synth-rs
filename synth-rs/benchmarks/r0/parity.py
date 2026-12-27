"""Compare elaborated RTL and independently simulate each emitted implementation."""
from run import HERE, FIXTURES, ROOT, EXAMPLES, NEGATIVE, invoke, simulate, require
from pathlib import Path
from tempfile import TemporaryDirectory
import json
from zipfile import ZipFile
import shutil
import sys

SLANG = "--slang" in sys.argv

PROFILE = "release" if "--m14" in sys.argv else "debug"
DRIVER = ROOT / "target" / PROFILE / "examples/parity"


def implementations(result, top):
    require(result.returncode == 0, result.stdout + result.stderr)
    require(f"{top} native UNSAT" in result.stdout, result.stdout)
    files = ["input.sv", "native.sv", "native_bits.sv"]
    if SLANG:
        require(f"{top} slang UNSAT" in result.stdout, "build parity with --features slang")
        files.extend(["slang.sv", "slang_bits.sv"])
    return files


def positive(top):
    folder = {"casts": HERE.parent / "r11", "comb": FIXTURES, "bank": FIXTURES, "memory": EXAMPLES}.get(top, HERE)
    bench = EXAMPLES if folder in (FIXTURES, EXAMPLES) else folder
    with TemporaryDirectory() as tmp:
        work = Path(tmp)
        shutil.copyfile(folder / f"{top}.sv", work / "input.sv")
        shutil.copyfile(bench / f"tb_{top}.sv", work / "tb.sv")
        result = invoke(work, DRIVER, top, "reset" if top == "startup" else "plain")
        files = implementations(result, top)
        traces = [simulate(work, top, name) for name in files]
        require(len(set(traces)) == 1, str(traces))
        print(result.stdout.strip(), traces[0])


def negative(name, expected, src, top="bad", mode="plain"):
    with TemporaryDirectory() as tmp:
        work = Path(tmp)
        (work / "input.sv").write_text(src)
        for frontend in (["native", "slang"] if SLANG else ["native"]):
            result = invoke(work, DRIVER, top, mode, frontend + "-only")
            code = expected
            if frontend == "slang":
                code = {"missing_child": "E_SLANG",
                        "bad_cast": "E_SLANG", "cast_target": "E_SLANG"}.get(name, expected)
            require(result.returncode == 1 and code in result.stderr and
                    not list(work.glob("*_bits.sv")) and not (work / (frontend + ".sv")).exists(),
                    name + " " + frontend + " " + result.stdout + result.stderr)
            print(name, frontend, result.stderr.strip().splitlines()[0])


def m14():
    folder = ROOT / "benchmarks/external"
    cases = json.loads((folder / "manifest.json").read_text())["cases"]
    with ZipFile(folder / "sources.zip") as archive:
        for top, count in [("arbiter", 769), ("uart_tx", 31245), ("axis_register", None)]:
            case = next(c for c in cases if c["top"] == top)
            source = "\n".join(archive.read(case["project"] + "/" + name).decode()
                                for name in case["sources"])
            if count is None:
                negative(top, "AfterReset replayed", source, top, "reset")
                continue
            with TemporaryDirectory() as tmp:
                work = Path(tmp)
                (work / "input.sv").write_text(source)
                result = invoke(work, DRIVER, top, "reset")
                bench = ROOT / f"benchmarks/generated/tb_{top}.sv"
                for name in implementations(result, top):
                    compile_sv = invoke(work, "iverilog", "-g2012", "-gstrict-expr-width",
                                        "-s", "tb", "-o", "sim", name, bench)
                    require(compile_sv.returncode == 0, compile_sv.stderr)
                    sim = invoke(work, "vvp", "-N", "sim")
                    require(sim.returncode == 0 and sim.stdout == f"PASS {count}\n",
                            name + sim.stdout + sim.stderr)
                print(result.stdout.strip(), "PASS", count)


if __name__ == "__main__":
    for top in ("accumulator", "ports", "lanes", "ordering", "comb", "bank", "memory", "startup", "casts"):
        positive(top)
    for name, (expected, body) in NEGATIVE.items():
        negative(name, expected, f"module bad(input a,b, output logic y);\n{body}\nendmodule\n")
    negative("bad_cast", "E_SYNTAX", "module bad(input a,b,output y);assign y=$signed(a,b);endmodule")
    negative("cast_target", "E_SYNTAX", "module bad(input a,output y);assign $unsigned(y)=a;endmodule")
    startup = (HERE / "startup.sv").read_text()
    negative("unqualified", "E_RESET", startup, "startup")
    unsafe = startup.replace("q=1", "q=1,r=1").replace("else q <= d;", "else begin q<=d; r<=d; end").replace("y=q;", "y=q^r;")
    negative("unsafe_start", "AfterReset replayed", unsafe, "startup", "reset")
    if "--m14" in sys.argv:
        m14()

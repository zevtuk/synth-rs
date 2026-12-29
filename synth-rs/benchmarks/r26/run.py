"""Exercise R20 through R25 and R27 against independent testbenches and mapped proofs."""
import hashlib
import json
from pathlib import Path
import subprocess
import sys
from tempfile import TemporaryDirectory
from zipfile import ZipFile

BENCH = Path(__file__).resolve().parents[1]
ROOT = BENCH.parent
LIB = ROOT / "examples/techlib"
PROJECTS = {
    "datapath": ["cc_pkg", "cc_binary_to_gray"],
    "interconnect_top": ["cc_stream_intf", "cc_stream_filter"],
    "fifo": ["cc_pkg", "cc_fifo"],
    "subsystem": ["cc_stream_intf", "ibex_counter"],
}
CASES = {"20":["channels"], "21":["wiring"], "22":["store","rom"],
         "23":["domains"], "24":["decode"], "25":list(PROJECTS), "27":["buses","views","computed","shared"]}


def run(cmd, cwd):
    result = subprocess.run(cmd, cwd=cwd, capture_output=True, text=True, timeout=180)
    if result.returncode:
        raise RuntimeError(f"{cmd}\n{result.stdout[-1300:]}\n{result.stderr[-2000:]}")
    return result.stdout


def extract(folder, work):
    manifest = json.loads((folder / "manifest.json").read_text())
    with ZipFile(folder / "sources.zip") as archive:
        if set(archive.namelist()) != set(manifest):
            raise ValueError("changed source inventory")
        for name, info in manifest.items():
            data = archive.read(name)
            if hashlib.sha256(data).hexdigest() != info["sha256"]:
                raise ValueError(name)
            path = work / name
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_bytes(data)


def qualify(number, top, frontend, work):
    folder = BENCH / ("r"+number)
    design = top
    if design == "computed":
        top = "views"
    bench = folder / f"tb_{top}.sv"
    liberty = LIB / "educational.lib"
    models = [LIB / "educational.v"]
    sources = [folder / f"{design}.sv"]
    flags = []
    defines = []
    if number == "25":
        extract(folder, work)
        sources[:0] = [work / (name+".sv") for name in PROJECTS[top]]
        defines = ["COMMON_CELLS_ASSERTS_OFF","NO_SYNOPSYS_FF"]
        flags = ["-I", str(work), *[f"-D {d}" for d in defines]]
        if top == "fifo":
            text = liberty.read_text().rstrip()
            liberty = work / "qualified.lib"
            liberty.write_text(text[:-1]+(folder / "extra.lib").read_text()+"}\n")
            models.append(folder / "extra.v")
    netlists = [work / (name+".sv") for name in ("word","bit","mapped")]
    script = "; ".join([f"read_liberty {liberty}", *[f"read_verilog {p}" for p in sources],
                         f"synth -frontend {frontend} -top {top} {' '.join(flags)}",
                         "stat", f"write_verilog {netlists[0]}", "bitblast", f"write_verilog {netlists[1]}",
                         "aig", "techmap", "stat", "equiv", f"write_verilog {netlists[2]}"])
    binary = ROOT / "target/release/synth-rs"
    if top == "fifo":
        base = LIB / "educational.lib"
        reduced = f"read_liberty {base}; read_verilog enable.sv; synth -frontend slang -top enable; bitblast; aig; techmap"
        for original in (reduced, script.replace(str(liberty), str(base))):
            failed = subprocess.run([binary, "-p", original], cwd=folder, text=True,
                                    capture_output=True, timeout=180)
            if failed.returncode != 1 or "E_MAP: DFF" not in failed.stderr or "no compatible" not in failed.stderr:
                raise RuntimeError(f"unexpected base-library result {failed}")
    log = run([binary, "-p", script], folder)
    if "active mapped proof Equivalent (UNSAT)" not in log:
        raise RuntimeError(log)

    def simulate(files, options=()):
        run(["iverilog","-g2012","-gstrict-expr-width","-s","tb","-o",work/"sim",
             *options,*files,bench],folder)
        return run(["vvp","-N",work/"sim"],folder)

    # Verilator rejects a computed modport and mis-simulates multiple
    # interface net drivers. Compare these two against flat references.
    reference = design in {"shared","computed"}
    if reference:
        source = simulate([folder / f"ref_{design}.sv"])
    elif number in ("20","25") or top == "views":
        run(["verilator","--binary","--timing","-Wno-fatal","--top-module","tb",
             "--Mdir",work/"obj","-I"+str(work),*["-D"+d for d in defines],*sources,bench],folder)
        source = run([work/"obj/Vtb"],folder)
    else:
        source = simulate(sources, ["-DFOUR_STATE"] if number == "24" else [])
    for trace in [source,simulate(netlists[:1]),simulate(netlists[1:2]),simulate([netlists[2],*models])]:
        if "PASS "+top not in trace.splitlines():
            raise RuntimeError(trace)
    stats = [line for line in log.splitlines() if line.startswith(("top:","bitblast:","techmap:"))]
    if len(stats) < 3:
        raise RuntimeError(log)
    origin = "reference" if reference else "source"
    print(f"PASS {frontend} {design} {origin} word bit mapped", *stats, sep="\n", flush=True)


if __name__ == "__main__":
    for key in sys.argv[1:] or CASES:
        number, _, frontend = key.partition(":")
        for top in CASES[number]:
            with TemporaryDirectory() as tmp:
                qualify(number, top, frontend or "slang", Path(tmp))

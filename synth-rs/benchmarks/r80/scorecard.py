"""Validate the frozen release evidence offline and render its readiness decisions."""
from collections import Counter
import gzip
import json
from pathlib import Path
from hashlib import sha256
import re
import runpy
import subprocess
import sys
from tempfile import TemporaryDirectory

from archive import HERE, pins

BENCH = HERE.parent
sys.path.insert(0, str(BENCH/"r75"))
from run import FRONTS, inventory, upstream_oracle
from report import check as check_external

TOPS = ("default", "icache")
ARITH = ("add-32", "alu-32", "add-128", "alu-128")


def read(path):
    with gzip.open(path) as stream:
        return json.load(stream)


def release_rows(files):
    with TemporaryDirectory() as tmp:
        for name in ("cases.txt", "tests.txt", "parity.txt", "results.json"):
            (Path(tmp)/name).write_text(files[name])
        audit = subprocess.check_output([sys.executable, "-B", BENCH/"r26/audit.py",
                                         "slang", tmp], text=True)
    count = int(re.search(r"(\d+) tests", audit)[1])
    if count < 590:
        raise ValueError("lost release tests")
    rows = {}
    for item in json.loads(files["results.json"]):
        result = item["actual"]
        rows.setdefault(item["id"], {})[item["frontend"]] = (
            "qualified" if result == "pass" else "blocked · "+result)
    return count, rows


def external_rows(results):
    cases = inventory()
    if set(results) != {c["id"] for c in cases}:
        raise ValueError("external corpus changed")
    rows = {}
    for case in cases:
        name = case["id"]
        data = results[name]
        if set(data["results"]) != set(FRONTS):
            raise ValueError(name)
        row = rows[name] = {}
        for front in FRONTS:
            reason = check_external(case, data, front)
            if reason:
                row[front] = "blocked · "+reason
            elif upstream_oracle(case):
                row[front] = "limited · Yosys oracle"
            else:
                row[front] = "qualified"
    return rows


def matrix(title, rows):
    lines = ["## "+title, ""]
    for front in FRONTS:
        totals = Counter(row[front].split()[0] for row in rows.values())
        lines.append(f"- {front} has {totals['qualified']} qualified, "
                     f"{totals['limited']} limited and {totals['blocked']} blocked.")
    lines += ["", "| Workload | Native | Slang |", "|---|---|---|"]
    for name, row in rows.items():
        lines.append(f"| `{name}` | {row['native']} | {row['slang']} |")
    return lines + [""]


def cpu_rows(cpu):
    if set(cpu["cases"]) != set(ARITH + TOPS):
        raise ValueError("missing CPU workload")
    baseline = read(BENCH/"r66/samples.json.gz")["cases"]
    rows = []
    for name in ARITH + TOPS:
        row = cpu["cases"][name]
        ref = read(BENCH/f"r69/{name}.json.gz")
        serial, parallel = row["samples"]
        flags = [] if name in ARITH else ["--proof-jobs", "4", "--memory-mib", "64"]
        if (row["inputs"] != ref["inputs"] or row["serial"] != ref["command"]
                or row["parallel"] != ref["command"].replace("-jobs 1", "-jobs 4 -memory-mib 512")
                or row["flags"] != flags):
            raise ValueError("changed replay "+name)
        hashes = serial["hashes"]
        if (hashes != parallel["hashes"] or hashes["stdout"] != sha256(row["stdout"].encode()).hexdigest()
                or "active mapped proof Equivalent (UNSAT)" not in row["stdout"]
                or any(min(s["wall_ns"], s["rss_kib"]) <= 0 for s in row["samples"])):
            raise ValueError("unverified export or proof "+name)
        old = baseline[name]
        if name in ARITH:
            q = old["qualification"]
            if hashes != old["samples"]["0-1-plain"]["hashes"] or q["proof"] != "equivalent":
                raise ValueError("arithmetic QoR no longer applies")
            rating = "qualified"
            quality = f"{q['cells']} cells, {q['area']:.2f} area, {q['delay_ns']:.3f} ns"
        else:
            rating = "limited"
            timing = row["timing"]
            verify = row["verified"]
            if (set(hashes) != {"core.sv", "core_bits.sv", "core_aig.sv", "core_mapped.sv", "stdout"}
                    or any(verify[k] != hashes[k] for k in ("core.sv", "core_mapped.sv"))
                    or verify["flat.v"] != timing["netlist_sha256"]
                    or timing["period_ns"] != 20 or timing["wire_load"] != "pin_only"
                    or timing["configuration"] != name):
                raise ValueError("unverified timing or simulation input "+name)
            for stage in ("mapped", "flat"):
                for test in ("directed", "seed=45", "seed=1"):
                    if f"PASS SG13G2 {name} {stage} {test} 768 cycles 464 output bits" not in row["simulation"]:
                        raise ValueError("missing simulation "+name)
            area = float(row["area"]["area_um2"])
            total = float(re.search(r"storage map: .* total area ([\d.]+)", row["stdout"])[1])
            if abs(area-total) > 1e-5 or row["area"]["instances"] != sum(row["area"]["cells"].values()):
                raise ValueError("area mismatch "+name)
            s = timing["slack_ns"]
            quality = (f"{area:,.1f} µm², pin-load setup {min(s['root_setup'], s['gated_setup']):.3f} ns, "
                       f"hold {min(s['root_hold'], s['gated_hold']):.3f} ns")
        times = " / ".join(f"{s['wall_ns']/1e9:.2f}" for s in (serial, parallel))
        peaks = " / ".join(f"{s['rss_kib']/1024:.1f}" for s in (serial, parallel))
        rows.append(f"| {name} | {rating} | {times} | {peaks} | {quality} |")
    return rows


def gpu_rows(cpu, path):
    summary = read(path)
    sys.path.insert(0, str(BENCH/"r72"))
    batches = runpy.run_path(str(BENCH/"r72/report.py"))["batches"]
    if set(summary["cases"]) != set(TOPS):
        raise ValueError("missing GPU input")
    if summary["cli"] != cpu["environment"]["cli"]:
        raise ValueError("different GPU input build")
    lines = [summary["gpu"]+". Times include transfers and verification.", "",
             "| Batch | Rating | Merges | CPU µs | CUDA µs |",
             "|---|---|---:|---:|---:|"]
    for name in ("exhaustive", *TOPS):
        if name == "exhaustive":
            batch = batches(summary[name], 1296)
        else:
            case = summary["cases"][name]
            if any(case[k] != v for k, v in cpu["cases"][name]["samples"][0].items()):
                raise ValueError("different serial trace "+name)
            if len(case["native_cut_ns"]) != 7 or not 0 < case["cut_ns"] < case["wall_ns"]:
                raise ValueError("invalid native cut measurements")
            batch = batches(summary[name], case["merges"])
        size = batch["native_batch"]
        t = batch["median_ns"][size]
        lines.append(f"| {name} | limited | {size:,} | {t['cpu']/1000:.2f} | {t['checked']/1000:.2f} |")
    return lines


def render(data, gpu):
    if data["pins"] != pins(BENCH):
        raise ValueError("changed evidence dependency")
    count, rows = release_rows(data["release"])
    env = data["cpu"]["environment"]
    lines = ["# R80 industrial readiness scorecard", "",
             "**Limited for two-state synthesis. Industrial signoff is blocked.**",
             "", f"All {count} tests passed. [Scope, assumptions and reproduction](README.md).",
             "", f"Source tree `{env['tree']}` on {env['cpu']} with {len(env['cpus'])} logical CPUs.",
             "", "## Verified CPU runs", "",
             "Each pair shows serial / parallel. Arithmetic QoR uses matching R66 exports. Ibex uses fresh area and slack measurements.", "",
             "| Design | Rating | Wall s | Peak MiB | QoR |", "|---|---|---:|---:|---|"]
    lines += cpu_rows(data["cpu"])
    lines += ["", "## Isolated two-leaf CUDA kernel", ""]
    lines += gpu_rows(data["cpu"], gpu)
    lines += ["", "## Earlier R79 routed SG13G2 assemblies at 20 ns", "",
              "The current Ibex exports differ. These typical open results apply only to the earlier assemblies. [All R79 views and endpoint errors](../r79/table.md).", "",
              "| Design | Rating | Worst setup ns | Worst hold ns | Recovery ns | Slew / cap violations | Route violations |",
              "|---|---|---:|---:|---:|---:|---:|"]
    physical = read(BENCH/"r79/observations.json.gz")
    for name in TOPS:
        top = physical[name]
        view = top["views"]["typ/open/routed"]
        s, v = view["slack"], view["violations"]
        lines.append(f"| {name} | blocked | {min(s['root_setup'], s['gated_setup']):.3f} | "
                     f"{min(s['root_hold'], s['gated_hold']):.3f} | {s['recovery']:.3f} | "
                     f"{v['slew']} / {v['cap']} | {top['drc']} |")
    lines += [""] + matrix("sv2-1.0 fixtures", rows)
    lines += matrix("External SystemVerilog probes", external_rows(data["external"]))
    return "\n".join(lines)


if __name__ == "__main__":
    folder = Path(sys.argv[1]) if len(sys.argv) > 1 else HERE
    print(render(read(folder/"evidence.json.gz"), folder/"samples.json.gz"), end="")

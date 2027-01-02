"""Qualify SG13G2 clock and data distribution against the R64 and R65 contracts."""
import argparse
from decimal import Decimal
import hashlib
import importlib.util
import json
from pathlib import Path
import re
import sys
from tempfile import TemporaryDirectory
from time import monotonic

from repair import HERE, BUF, PREFIX, LIMIT, select, rewrite, verify, check

sys.path.insert(0, str(HERE.parent / "r64"))
import qualify
import sg13g2

spec = importlib.util.spec_from_file_location("timing", HERE.parent / "r65/run.py")
timing = importlib.util.module_from_spec(spec)
spec.loader.exec_module(timing)


def library():
    lib = sg13g2.sources()["sg13g2_stdcell" + sg13g2.CORNER]
    def cell(kind):
        return lib.split(f"cell ({kind}) {{")[1].split("\n  }")[0]

    buf = cell(BUF)
    check('function : "A";' in buf and 'timing_sense : positive_unate;' in buf,
          "buffer polarity")
    for kind in (BUF, "sg13g2_and2_1", "sg13g2_dfrbpq_1"):
        check(re.findall(r"\bmax_capacitance : ([\d.]+);", cell(kind)) == ["0.3"],
              "driver limit")
    check("default_max_transition : 2.5074;" in lib, "slew limit")
    return sg13g2.area(buf)


def electrical(work, drivers, repaired):
    check("R70 complete" in (work / "sta.log").read_text(), "incomplete STA")
    slews = [line for line in (work / "sta.log").read_text().splitlines() if " ^ " in line]
    nets = re.split(r"^Net ", (work / "loads.rpt").read_text(), flags=re.M)[1:]
    records = {}
    for pin, line, net in zip(drivers, slews, nets, strict=True):
        check(line.startswith(pin + " ^ ") and f" {pin} output " in net and
              "Number of drivers: 1\n" in net, f"driver mismatch {pin}")
        values = re.findall(r"\d+\.\d+", line[len(pin):])
        check(len(values) in (2, 4), f"missing slew {line}")
        slew = max(map(float, values))
        cap = float(re.search(r"Total capacitance: (?:[\d.]+-)?([\d.]+)\n", net)[1])
        count = int(re.search(r"Number of loads: (\d+)", net)[1])
        records[pin] = dict(cap_pf=cap, slew_ns=slew, loads=count)
        if repaired:
            check(0 < count <= LIMIT and 0 < cap <= 0.3 and 0 < slew <= 2.5074,
                  f"overload at {pin}: {records[pin]}")
        else:
            check(cap > 0.3 and slew > 2.5074, f"expected baseline overload at {pin}")
    latency = (work / "latency.rpt").read_text().split("Clock gated\n")[1].split("fall ->")[0]
    bounds = [float(x) for x in re.findall(r"([\d.]+)\s+network latency ", latency)]
    check(len(bounds) == 2 and 0 < bounds[0] <= bounds[1], "missing gated latency")
    return dict(drivers=records, gated_rise_network_ns=bounds)


def violations(work):
    text = (work / "violations.rpt").read_text()
    hits = set()
    for block in re.split(r"^max ", text, flags=re.M)[1:]:
        kind = block.splitlines()[0]
        hits.update((kind, line.split()[0]) for line in block.splitlines() if "(VIOLATED)" in line)
    check(len(hits) == text.count("(VIOLATED)"), "unrecognized violations")
    return hits


def measure(source, dest, name, drivers, audit):
    dest.mkdir()
    script = "set drivers {" + " ".join(drivers) + "}\n" + (HERE / "drivers.tcl").read_text()
    timing.analyze(source, dest, name, "sta", 20.0, audit=audit, extra_tcl=script)
    result = json.loads((dest / "summary.json").read_text())
    result.update(electrical(dest, drivers, len(drivers) > 2))
    result["area_um2"] = json.loads((source / "area.json").read_text())["area_um2"]
    result["violating_pins_by_check"] = len(violations(dest))
    return result


def run(source, dest, name):
    times = {}
    start = monotonic()
    path = source / "core_mapped.sv"
    text = path.read_text()
    choice = select(text, name)
    changed, plans = rewrite(text, choice, timing.CONFIGS[name][0])
    drivers = list(plans)
    added = [PREFIX + node + "/X" for parents, _ in plans.values() for node in parents]
    area = Decimal(json.loads((source / "area.json").read_text())["area_um2"])
    total = area + library() * len(added)
    times["plan_and_rewrite"] = monotonic() - start
    with TemporaryDirectory(dir=dest) as folder:
        work = Path(folder)
        sources = qualify.ibex.unpack(work, top=True)
        sg13g2.build(work)
        (work / "core_mapped.sv").write_text(text)
        qualify.audit(work, name, area)
        check((work / "flat.v").read_bytes() == (source / "flat.v").read_bytes(), "stale flat")
        old = {}
        times["baseline_audit"] = monotonic() - start - times["plan_and_rewrite"]
        tick = monotonic()
        before = measure(source, dest / "before", name, drivers, old.update)
        times["baseline_sta"] = monotonic() - tick
        tick = monotonic()
        (work / "core_mapped.sv").write_text(changed)
        qualify.audit(work, name, total)
        times["repaired_audit"] = monotonic() - tick
        tick = monotonic()
        after = measure(work, dest / "after", name, drivers + added,
                        lambda mod: verify(old, mod, plans))
        times["repaired_sta_and_equivalence"] = monotonic() - tick
        for file in ("ibex.sdc", "timing.tcl"):
            check((dest / "before" / file).read_bytes() == (dest / "after" / file).read_bytes(), file)
        new = violations(dest / "after") - violations(dest / "before")
        check(not new, f"new electrical violations {sorted(new)[:5]}")
        tick = monotonic()
        qualify.simulate(work, name, sources)
        times["replay"] = monotonic() - tick
        qualify.export(work, dest / "assembly")
    times["total"] = monotonic() - start
    result = dict(choice=choice, seconds=times, before=before, after=after,
                  sdc_sha256=hashlib.sha256((dest / "after/ibex.sdc").read_bytes()).hexdigest())
    (dest / "result.json").write_text(json.dumps(result, indent=2, sort_keys=True)+"\n")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--input", type=Path, default=Path("build/r64"))
    parser.add_argument("--out", type=Path, default=Path("build/r70"))
    parser.add_argument("--top-config", choices=timing.CONFIGS, action="append")
    args = parser.parse_args()
    args.out.mkdir(exist_ok=True, parents=True)
    for name in args.top_config or timing.CONFIGS:
        dest = args.out / name
        if dest.exists():
            parser.error(f"output exists at {dest}")
        with TemporaryDirectory(dir=args.out) as tmp:
            run(args.input / name, Path(tmp), name)
            Path(tmp).rename(dest)

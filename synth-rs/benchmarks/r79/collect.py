"""Reduce R79 logs to a portable, independently rescorable endpoint inventory."""
import argparse
import gzip
import json
import re
from itertools import product
from pathlib import Path

from measure import TOPS, CORNERS, MODES, STAGES, HERE, digest, validate, r65
import connectivity

GROUPS = ("root_max", "root_min", "gated_max", "gated_min")
check = r65.check


def endpoints(folder, group, path_pins):
    rows = []
    for line in (folder/(group+".ends")).read_text().splitlines():
        if line.endswith(("(MET)", "(VIOLATED)")):
            parts = line.split()
            rows.append((parts[0], float(parts[-2])))
    paths = json.loads((folder/(group+".json")).read_text())["checks"]
    check(20 <= len(rows) < 10000 and len(paths) == 20, f"missing endpoints {folder}/{group}")
    check(len({p for p, _ in rows}) == len(rows), "duplicate endpoint")
    clock, kind = group.split("_")
    for (pin, slack), path in zip(rows, paths):
        for key in ("source_path", "source_clock_path", "target_clock_path"):
            path_pins.update(item["pin"] for item in path.get(key, []))
        check(pin == path["endpoint"] and clock == path["target_clock"] == path["path_group"]
              and kind == path["path_type"] and abs(path["slack"]*1e9-slack) <= max(.001, .005*abs(slack)),
              f"inconsistent path {folder}/{group} {pin}")
    return rows


def collect(folder, top, stage, corner, mode):
    dest = folder/f"{stage}-{corner}-{mode}"
    def read(name):
        return (dest/name).read_text()
    log = read("sta.log")
    gated, widths = r65.CONFIGS[top]
    check("R79_DONE" in log and "Warning:" not in log and "Error:" not in log, str(dest))
    check(f"EDGE gated {gated}\n" in log and f"EDGE root {gated+4+len(widths)}\n" in log,
          f"clock coverage {dest}")
    check(not read("coverage.rpt").strip(), f"check_setup {dest}")
    check(re.findall(r"^(\w+)\s+20\.00\s", read("clocks.rpt"), re.M) == ["root", "gated"],
          "clock definitions changed")
    check(digest(dest/"ibex.sdc") == digest(folder/"ibex.sdc"), "unreviewed SDC")
    libs = list(dest.glob("*.lib"))
    check(len(libs) == (3 if widths else 1), "wrong library count")
    for lib in libs:
        original = folder.parent/"pdk"/lib.name
        check("_"+corner+"_" in lib.name, "mixed corners")
        if lib.name.startswith("sg13"):
            check(lib.read_text() == r65.pin_load_only(original.read_text()), "changed NLDM")
        else:
            check(digest(lib) == digest(original), "changed macro")
    slack, load = r65.collect(dest, widths, next(dest.glob("sg13*.lib")).read_text())
    for k in ("max", "min"):
        check(read("async_"+k+".rpt").startswith("Startpoint: rst_ni "), "reset path")
    # Retain the largest incremental step on the worst gated setup path.
    # OpenSTA full reports can combine a wire increment and a cell delay.
    steps = re.findall(r"^\s*([\d.]+)\s+([\d.]+)\s+([\d.]+)\s+[\d.]+\s+[\^v] (\S+) \((sg13g2_\w+)\)",
                       read("gated_max.rpt"), re.M)
    cap, slew, delay, pin, cell = max(steps, key=lambda step: float(step[2]))
    step = dict(cap_pf=float(cap), slew_ns=float(slew), delay_ns=float(delay), pin=pin, cell=cell)
    path_pins = set()
    groups = {g: endpoints(dest, g, path_pins) for g in GROUPS}
    missing = set()
    annotation = None
    if stage != "flat":
        text = read("annotation.rpt")
        counts = re.findall(r"Found (\d+) (?:partially )?unannotated drivers", text)
        check(len(counts) == 2, f"missing annotation {dest}")
        check(digest(dest/"design.spef") == digest(folder/(stage+".spef")), "wrong SPEF")
        missing = {s.strip() for s in text.splitlines() if s.startswith(" ")}
        check(len(missing) == sum(map(int, counts)), "incomplete driver inventory")
        annotation = dict(unannotated=int(counts[0]), partial=int(counts[1]),
                          spef=digest(dest/"design.spef"))
    return dict(sta=log.splitlines()[0], netlist=digest(dest/"design.v"),
                libraries={p.name: digest(p) for p in libs},
                gated=gated, root_including_generated=gated+4+len(widths),
                annotation=annotation, slack=slack, gate=load,
                violations={k: read(k+".rpt").count("(VIOLATED)") for k in ("slew", "cap")},
                missing_on_paths=sorted(path_pins & missing), gated_max_step=step, groups=groups)


def capture(root, stages, *, validate_input=validate):
    pins = json.loads((HERE/"pdk.json").read_text())
    for path, sha in pins["sha256"].items():
        check(digest(root/"pdk"/Path(path).name) == sha, path)
    result = {}
    for top in TOPS:
        folder = root/top
        validate_input(folder)
        log = (folder/"place.log").read_text()
        check("R79_DONE" in log, "placement incomplete")
        row = dict(version=log.splitlines()[0], cts_warnings=log.count("WARNING CTS-0179] No paths found"),
                   macro_warnings=log.count("WARNING MPL-0002"), views={})
        if "routed" in stages:
            route = (folder/"route.log").read_text()
            check("R79_DONE" in route and "IDEAL_RAIL one_" in route and "IDEAL_RAIL zero_" in route,
                  f"missing extraction {top}")
            audit = (folder/"routed.log").read_text()
            routed = re.search(r"R79 signal_routed (\d)", audit)
            check(routed and "R79_DONE" in audit, "missing route coverage")
            row["signal_routed"] = bool(int(routed[1]))
            stats = re.search(r"Extract (\d+) nets, (\d+) rsegs, (\d+) caps, (\d+) ccs", route)
            check(stats and all(int(n) > 0 for n in stats.groups()), "missing extraction statistics")
            row["extracted"] = dict(zip(("nets", "resistors", "capacitors", "couplings"),
                                        map(int, stats.groups())))
            row["grid_warnings"] = route.count("WARNING DRT-0418")
            row["iterations"] = [int(x) for x in re.findall(r"Number of violations = (\d+)", route)]
            drc = (folder/"drc.rpt").read_text()
            row["drc"] = drc.count("violation type:")
            row["drc_sample"] = drc.splitlines()[:3]
            check(row["iterations"] and row["drc"] == row["iterations"][-1], "DRC count")
        original = connectivity.read(folder/"flat.v")
        row["connectivity"] = {}
        for stage in stages:
            if stage == "flat":
                continue
            path = folder/f"{stage}-typ-open"/"design.v"
            sha = digest(path)
            if sha not in row["connectivity"]:
                row["connectivity"][sha] = connectivity.compare(original, connectivity.read(path))
        del original
        for corner, mode, stage in product(CORNERS, MODES, stages):
            row["views"][f"{corner}/{mode}/{stage}"] = collect(folder, top, stage, corner, mode)
        result[top] = row
    return result


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("root", type=Path)
    parser.add_argument("output", type=Path)
    args = parser.parse_args()
    data = capture(args.root, STAGES)
    args.output.write_bytes(gzip.compress(json.dumps(data, separators=(",", ":")).encode(), mtime=0))

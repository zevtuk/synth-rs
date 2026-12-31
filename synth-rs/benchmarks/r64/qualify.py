"""Run SG13G2 mapping and upstream Ibex differential tests offline."""
import argparse
from collections import Counter
from decimal import Decimal
import json
from pathlib import Path
import re
import shutil
import sys
from tempfile import TemporaryDirectory

import sg13g2

ROOT = sg13g2.HERE.parents[1]
sys.path.insert(0, str(ROOT / "benchmarks/r31"))
import run as ibex
import top_sim


def synthesize(work, name):
    config = top_sim.CONFIGS[name]
    cache = name == "icache"
    sg13g2.build(work)
    sources = ibex.unpack(work, top=True)
    cells = {"IHP_ICGQ": "1"}
    if cache:
        cells.update(IHP_RAM256X22="2", IHP_RAM256X64="2")
    log = ibex.qualify_logic(work, sources, config, top="ibex_top", ports=97 if cache else 73,
                             outputs=849 if cache else 465, prefix="u_ibex_core.", library="sg13g2",
                             storage_target=(cells, 285397.9424 if cache else 38.1024))
    return sources, Decimal(re.search(r"storage map: .* total area ([\d.]+)", log)[1])


def initialize(work, config, cache, flat):
    # Give only unreset flops the reference simulator's startup state.
    text = (work / "core_mapped.sv").read_text()
    names = re.findall(r"^  \\IHP_DFFE? (\w+) ", text, re.M)
    if len(set(names)) != config.unreset or len(names) != config.unreset:
        raise ValueError(("unexpected unreset count", len(names)))
    def instance(path):
        return f"dut.\\{path} " if flat else f"dut.{path}"

    pins = [instance(f"__synth_logic.{inst}.ff") + ".RESET_B" for inst in names]
    init = [f"force {pin} = 1'b0;" for pin in pins]
    init += ["#0;"] + [f"release {pin};" for pin in pins]
    if cache:
        for bank in range(4):
            path = instance(f"__synth_sram{bank}.ram") + ".i_SRAM_1P_behavioral_bm_bist"
            init += [f"{path}.dr_r = '0;", f"for (int j=0;j<256;j++) {path}.memory[j] = '0;"]
    return "\n    ".join(init)


def simulate(work, name, sources):
    cache = name == "icache"
    config = top_sim.CONFIGS[name]
    inputs, outputs = top_sim.interface(work)
    top_sim.compile_source(work, sources, ibex.run, inputs, outputs, cache)
    traces = []
    for seed in (None, ibex.SEEDS[0], 1):
        program = None if seed is None else top_sim.generate(seed, config.samples, icache=cache)
        traces.append((seed, top_sim.record(work, ibex.run, inputs, outputs, program, cache)))
    (work / "mapped.f").write_text("models.v\nbindings.v\ncore_mapped.sv\n")
    for stage in ("mapped", "flat"):
        tb = top_sim.bench(inputs, outputs, cache, False)
        tb += top_sim.replay_driver(inputs, initialize(work, config, cache, stage == "flat"))
        (work / "tb.sv").write_text(tb)
        ibex.run(work, "iverilog", "-g2012", "-gstrict-expr-width", "-DSYNTHESIS", "-s", "tb",
                 "-o", "sim", "-f", stage + ".f", "tb.sv")
        for seed, rows in traces:
            top_sim.compare(f"{name} {stage}", outputs, rows, top_sim.replay(work, ibex.run, rows))
            print("PASS SG13G2", name, stage, "directed" if seed is None else f"seed={seed}",
                  config.samples, "cycles", sum(outputs.values()), "output bits", flush=True)


def audit(work, name, expected_area):
    # Only flatten structural bindings. Keep the PDK cells opaque to Yosys.
    ibex.run(work, "yosys", "-qp", "read_verilog bindings.v core_mapped.sv; "
             "hierarchy -top ibex_top; flatten; write_json net.json; write_verilog -noattr flat.v")
    cells = json.loads((work / "net.json").read_text())["modules"]["ibex_top"]["cells"]
    counts = Counter(c["type"] for c in cells.values() if c["type"] != "$scopeinfo")
    raw = sg13g2.sources()
    costs = {}
    for file, lib in raw.items():
        if file.endswith(sg13g2.CORNER):
            for block in re.split(r'\bcell\s*\(', lib)[1:]:
                costs[block.split(")")[0]] = sg13g2.area(block)
    if counts.keys() - costs.keys():
        raise ValueError(("non-PDK leaf", counts.keys() - costs.keys()))
    total = sum(costs[k] * count for k, count in counts.items())
    if abs(total - expected_area) > Decimal("0.00001"):
        raise ValueError(("area mismatch", total, expected_area))
    macros = {k: count for k, count in counts.items() if k.startswith("RM_")}
    expected = {f"RM_IHPSG13_1P_256x{w}_c2_bm_bist": 2 for w in (32, 64)} if name == "icache" else {}
    if macros != expected or counts["sg13g2_dllrq_1"] != 1:
        raise ValueError(("wrong storage", counts))
    report = dict(area_um2=str(total), instances=sum(counts.values()), cells=counts)
    (work / "area.json").write_text(json.dumps(report, indent=2, sort_keys=True)+"\n")
    # Preserve the reset contract on the flattened export too.
    contract = (work / "core_mapped.sv").read_text().splitlines()[0]
    flat = work / "flat.v"
    flat.write_text(contract + "\n" + flat.read_text())
    (work / "flat.f").write_text("models.v\nflat.v\n")
    ibex.run(work, "iverilog", "-g2012", "-DSYNTHESIS", "-s", "ibex_top", "-o", "/dev/null",
             "-f", "flat.f")
    print("PASS SG13G2", name, report["instances"], "PDK instances", total, "um^2", flush=True)


def export(work, dest):
    dest.mkdir(parents=True)
    for file in ("area.json", "flat.f", "flat.v", "mapped.f", "core_mapped.sv", "models.v",
                 "bindings.v", "storage.cells", "sg13g2.lib", "IHP-LICENSE", "LICENSE",
                 "NOTICE", "CREDITS.md"):
        shutil.copyfile(work / file, dest / file)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--top-config", choices=top_sim.CONFIGS, action="append")
    parser.add_argument("--out", type=Path, help="keep verified assemblies under this directory")
    args = parser.parse_args()
    for name in args.top_config or top_sim.CONFIGS:
        if args.out and (args.out / name).exists():
            parser.error(f"output already exists for {name}")
        with TemporaryDirectory() as folder:
            work = Path(folder)
            sources, total = synthesize(work, name)
            audit(work, name, total)
            simulate(work, name, sources)
            if args.out:
                export(work, args.out / name)


if __name__ == "__main__":
    main()

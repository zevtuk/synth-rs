"""P3. Change only the reduction strategy for the P2 native graph."""
import argparse
import json
from pathlib import Path
import shutil

import compare
import crossover


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("output", type=Path)
    parser.add_argument("--widths", nargs="+", type=int, choices=compare.WIDTHS, default=compare.WIDTHS)
    args = parser.parse_args()
    out = args.output.resolve()
    source, miters, proofs, report = crossover.prepare(out)
    formal, proof = miters["synth-rs"], proofs["synth-rs"]
    for width in args.widths:
        rtl = compare.specialize(source, width)
        rows = {}
        for mode in ("balanced", "csa31", "csa63"):
            folder = out / f"{width}-{mode}"
            (folder / "src").mkdir(parents=True)
            (folder / "src/cc_popcount.sv").write_text(rtl)
            script = crossover.SYNTH.replace("synth -top", f"synth -reduction {mode} -top")
            gates, roots = crossover.lower(folder, "synth-rs", width, script)
            sig = crossover.signature(gates, roots, width)
            native = crossover.native_control(folder, width, formal, proof)
            abc_dir = out / f"{width}-{mode}-abc"
            shutil.copytree(folder / "src", abc_dir / "src")
            shutil.copyfile(folder / "graph.aig", abc_dir / "graph.aig")
            abc = crossover.mapping(abc_dir, "abc", width, sig, formal, proof)
            rows[mode] = dict(graph=sig, native=native, abc=abc)
            for mapper, result in (("native", native), ("abc", abc)):
                baseline = rows["balanced"][mapper]
                if result["source_sha256"] != rows["balanced"]["native"]["source_sha256"]:
                    raise ValueError("different sources")
                result["area_change_pct"] = round(100 * (result["area"] / baseline["area"] - 1), 2)
                result["depth_change"] = result["depth"] - baseline["depth"]
                print(width, mode, mapper, result["area"], result["depth"],
                      result["area_change_pct"], result["depth_change"], flush=True)
        report["results"].append(dict(width=width, rows=rows))
    (out / "report.json").write_text(json.dumps(report, indent=2) + "\n")


if __name__ == "__main__":
    main()

"""Time verified builds across a cold cache, warm cache and a single RTL edit."""
import argparse
import json
from pathlib import Path
import sys

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent / "r66"))
from measure import CLI, digest, launch, prepare, save
from spans import parse


def measure(out, name, cli):
    out.mkdir(parents=True)
    scripts, outputs = prepare(out, name, None)
    top = out/"ibex_top.sv"
    original = top.read_text()
    edited = original.replace("assign core_sleep_o = ~clock_en;", "assign core_sleep_o = clock_en;")
    if original == edited:
        raise ValueError("edit target missing")
    reference = json.loads((HERE.parent/"r72/reference.json").read_text())[name]["hashes"]
    data = dict(cli=digest(cli), case=name, script=scripts["1"], samples={})
    for mode, state in [("cold", "miss"), ("warm", "hit"), ("clean", None),
                        ("edit", "miss"), ("clean_edit", None)]:
        if mode == "edit":
            top.write_text(edited)
        flags = ["--cover-cache", "cache"] if state else []
        result = launch(out, scripts["1"], True, out/mode, outputs, binary=cli, flags=flags)
        spans = parse((out/f"{mode}.stderr").read_text())
        markers = [s.name for s in spans if s.name.startswith("cover.cache.")]
        if markers != (["cover.cache."+state] if state else []):
            raise ValueError((mode, markers))
        select, = [s for s in spans if s.name == "cover.select"]
        result.update(state=state, select_ns=select.duration, top=digest(top),
                      queries=sum(s.queries for s in spans),
                      cache_bytes=sum(f.stat().st_size for f in (out/"cache").glob("*.cover")))
        if mode == "edit":
            if result["hashes"]["core_mapped.sv"] == reference["core_mapped.sv"]:
                raise ValueError("stale mapped export")
            reference = result["hashes"]
        if reference != result["hashes"]:
            raise ValueError(f"proof log or export mismatch on {mode}")
        data["samples"][mode] = result
        print(name, mode, result["wall_ns"]/1e9, result["select_ns"]/1e9, flush=True)
        save(out/"latency.json", data)
    if digest(cli) != data["cli"]:
        raise ValueError("executable changed")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("out", type=Path)
    parser.add_argument("--case", choices=("default", "icache"), default="default")
    parser.add_argument("--cli", type=Path, default=CLI)
    args = parser.parse_args()
    measure(args.out.resolve(), args.case, args.cli.resolve())

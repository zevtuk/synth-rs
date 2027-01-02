"""Generate control and instrumented exports for the frozen PULP FIFO."""
import gzip
from hashlib import sha256
import json
from pathlib import Path
import subprocess
import sys
from zipfile import ZipFile

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent/"r66"))
from measure import CLI, digest, launch, sg13g2
from spans import parse

PIN = "b296e921ef654234fd155db8ddea8cfda3d1c64e7e822219018498165335234a"
SCRIPT = ("read_liberty sg13g2.lib; read_verilog cc_pkg.sv; read_verilog cc_fifo.sv; "
          "synth -frontend slang -top cc_fifo -I . -D COMMON_CELLS_ASSERTS_OFF -D NO_SYNOPSYS_FF; "
          "stat; bitblast; stat; aig; stat; techmap 2; equiv; write_verilog mapped.sv")


def run(work):
    if digest(HERE/"model.json") != PIN:
        raise ValueError("model changed after freeze")
    work.mkdir(parents=True)
    src = HERE.parent/"r25"
    manifest = json.loads((src/"manifest.json").read_text())
    inputs = {}
    with ZipFile(src/"sources.zip") as bundle:
        for name, item in manifest.items():
            if item["repository"] != "pulp-platform/common_cells":
                continue
            path = work/name
            path.parent.mkdir(exist_ok=True, parents=True)
            path.write_bytes(bundle.read(name))
            inputs[name] = digest(path)
            if inputs[name] != item["sha256"]:
                raise ValueError(name)
    sg13g2.build(work)
    samples = []
    reports = None
    for i in range(6):
        script = SCRIPT if not i else SCRIPT.replace("; stat;", "; report_paths all; stat;")
        stem = work/str(i)
        sample = launch(work, script, True, stem, ["mapped.sv"])
        lines = stem.with_suffix(".stdout").read_text().splitlines(keepends=True)
        plain = "".join(s for s in lines if not s.startswith("R67_"))
        sample["hashes"]["stdout"] = sha256(plain.encode()).hexdigest()
        if i:
            new = sorted(s for s in lines if s.startswith("R67_"))
            if (reports is not None and reports != new) or sample["hashes"] != samples[0]["hashes"]:
                raise ValueError("changed paths, exports or proof log")
            reports = new
            spans = parse(stem.with_suffix(".stderr").read_text())
            calls = [s for s in spans if s.name == "report_paths"]
            sample.update(elapsed_ns=[s.duration for s in calls], first_ns=calls[0].end-spans[0].start)
        samples.append(sample)
    subprocess.run(["yosys", "-qp", "read_verilog bindings.v mapped.sv; hierarchy -top cc_fifo; "
                    "flatten; write_verilog -noattr flat.v"], cwd=work, check=True)
    data = dict(model=PIN, script=SCRIPT, binary=digest(CLI), sources=inputs, reports=reports,
                proof=plain, samples=samples, flat=digest(work/"flat.v"),
                mapping_lib=digest(work/"sg13g2.lib"), bindings=digest(work/"bindings.v"))
    (work/"early.json.gz").write_bytes(gzip.compress(json.dumps(data).encode(), mtime=0))


if __name__ == "__main__":
    run(Path(sys.argv[1]).resolve())

"""Contract physical clock buffers and compare named pin partitions against R65."""
import json
from pathlib import Path
import re
import subprocess
from tempfile import TemporaryDirectory


def require(ok, message):
    if not ok:
        raise ValueError(message)


def normalize(src, dest):
    # OpenROAD's Verilog writer emits implicit ideal power nets for literals.
    # Reconstruct them only for this pinned flow. Audit every bit afterwards.
    text = src.read_text()
    for name, bit in [("one_", "1"), ("zero_", "0")]:
        text, n = re.subn(r"\b"+name+r"\b", "1'b"+bit, text)
        require(n, "missing rail "+name)
    dest.write_text(text)


def read(src, top="ibex_top"):
    with TemporaryDirectory() as d:
        out = Path(d)/"net.json"
        subprocess.run(["yosys","-q","-p",f'read_verilog "{src}"; write_json "{out}"'],
                       check=True, timeout=120)
        return json.loads(out.read_text())["modules"][top]


def compare(a, b):
    buffers = {}
    extras = b["cells"].keys() - a["cells"].keys()
    for name in extras:
        cell = b["cells"][name]
        pins = cell["connections"]
        if re.fullmatch(r"clkload\d+", name) and set(pins) == {"A"}:
            # CTS may balance sink capacitance with a single input and no output.
            require(re.fullmatch(r"sg13g2_(inv_(1|2|4)|buf_(4|8|16))", cell["type"])
                    and len(pins["A"]) == 1 and isinstance(pins["A"][0], int), name)
            continue
        require(re.fullmatch("sg13g2_buf_(4|8|16)", cell["type"]) and set(pins) == {"A","X"}, name)
        x, = pins["X"]
        require(isinstance(x, int) and x not in buffers, name)
        buffers[x], = pins["A"]
    forward, reverse = {}, {}

    def match(old, new, name):
        for left, right in zip(old, new, strict=True):
            seen = set()
            while right in buffers:
                require(right not in seen, "buffer cycle")
                seen.add(right)
                right = buffers[right]
            if isinstance(left, str) or isinstance(right, str):
                require(left == right, f"{name} changed constant {left} {right}")
            else:
                require(forward.setdefault(left, right) == right and
                        reverse.setdefault(right, left) == left, "net changed at "+name)

    require(a["ports"].keys() == b["ports"].keys(), "ports")
    for n, p in a["ports"].items():
        require(p["direction"] == b["ports"][n]["direction"], n)
        match(p["bits"], b["ports"][n]["bits"], n)
    for n, c in a["cells"].items():
        other = b["cells"][n]
        require(c["type"] == other["type"], n)
        pins = other["connections"]
        require(c["connections"].keys() == pins.keys(), f"pins {n}: {pins.keys()} {c['connections'].keys()}")
        for p, bits in c["connections"].items():
            match(bits, pins[p], n+"/"+p)
    return dict(original=len(a["cells"]), buffers=len(buffers), dummy=len(extras)-len(buffers))

"""Bounded, equal-depth distribution for the pinned R64 structural export."""
from collections import Counter
import gzip
import hashlib
import json
import re
from pathlib import Path

HERE = Path(__file__).resolve().parent
BUF = "sg13g2_buf_1"
PREFIX = "__synth_logic."
CLOCK = r"\__synth_latch0_clk "
GATE = "__synth_latch0_q_cell_0.gate/X"
LIMIT = 16


def check(ok, message):
    if not ok:
        raise ValueError(message)


def select(text, name):
    with gzip.open(HERE.parent / f"r67/{name}.json.gz") as stream:
        sample = json.load(stream)
    check(hashlib.sha256(text.encode()).hexdigest() == sample["reference"]["mapped"],
          "stale R67 mapped IDs")
    rows = [line.split("\t") for line in sample["reports"]
            if line.startswith("R67_V1\tbit\tweighted\tsetup\t") and
            line.split("\t")[9] == CLOCK.strip("\\ ") + ":Posedge"]
    # Peak is a path feature. Refine the candidate set using actual external loads.
    pins = Counter(re.findall(r"\.\\\w+ \((_n\d+)\)", text))
    outputs = dict(re.findall(r" _u(\d+) .*?\\Q \((_n\d+)\)", text))
    rows = [r for r in rows if r[11] in outputs and pins[outputs[r[11]]] > LIMIT + 1]
    peak = max(int(re.match(r"peak_loads=(\d+)", r[12])[1]) for r in rows)
    candidates = [r for r in rows if r[12].startswith(f"peak_loads={peak},")]
    row = max(candidates, key=lambda r: (pins[outputs[r[11]]], -int(r[11])))
    return dict(peak_loads=peak, endpoint=row[6], source=row[10], unit="_u"+row[11],
                net=outputs[row[11]], external=pins[outputs[row[11]]]-1)


def tree(tag, sinks, bound=LIMIT):
    """Return buffer -> parent and sink -> leaf maps, root represented by None."""
    check(bound >= 2 and len(sinks) > bound and len(set(sinks)) == len(sinks), "invalid sinks")
    parents, leaves = {}, {}
    level = sorted(sinks)
    while len(level) > bound:
        count = (len(level) + bound - 1) // bound
        new = []
        for i in range(count):
            node = f"r70_{tag}_{len(parents)}"
            parents[node] = None
            new.append(node)
            for item in level[i*len(level)//count:(i+1)*len(level)//count]:
                if item in parents:
                    parents[item] = node
                else:
                    leaves[item] = node
        level = new
    return parents, leaves


def rewrite(text, choice, gated):
    check("r70_" not in text, "reserved buffer name")
    declarations, plans = [], {}
    for tag, net, driver, expected in (
            ("clk", CLOCK, GATE, gated),
            ("data", choice["net"], PREFIX + choice["unit"] + ".ff/Q", choice["external"])):
        pattern = re.compile(r"^  \\(\w+) (_u\d+) \([^;\n]*?\.\\(\w+) \((" +
                             re.escape(net) + r")\)", re.M)
        matches = []
        for m in pattern.finditer(text):
            cell, unit, pin, _ = m.groups()
            if tag == "clk":
                check(cell.startswith("IHP_DFF") and pin == "CK", "unexpected gated pin")
                sink = unit + ".ff/CLK"
            elif unit == choice["unit"] and pin == "Q":
                continue
            else:
                check(cell.startswith("sg13g2_") and pin in ("A", "B"), "unexpected data pin")
                sink = unit + "/" + pin
            matches.append((m.span(4), PREFIX + sink))
        check(len(matches) == expected, f"missing {tag} loads")
        parents, leaves = tree(tag, [sink for _, sink in matches])
        plans[driver] = parents, leaves
        declarations.extend(f"  wire {node}_x;" for node in parents)
        for node, parent in parents.items():
            source = parent + "_x" if parent else net
            declarations.append(f"  {BUF} {node} (.A({source}), .X({node}_x));")
        start, parts = 0, []
        for (lo, hi), sink in matches:
            parts.extend((text[start:lo], leaves[sink] + "_x"))
            start = hi
        text = "".join(parts) + text[start:]
    at = text.index("  \\sg13g2_")
    return text[:at] + "\n".join(declarations) + "\n" + text[at:], plans


def verify(before, after, plans, *, buffer=BUF):
    """Prove identity by contracting only audited buffer arcs on the re-read flat graph."""
    check(buffer in (BUF, "sg13g2_buf_4"), "unverified buffer type")
    cells = after["cells"]
    added = {PREFIX+n for parents, _ in plans.values() for n in parents}
    check(cells.keys() == before["cells"].keys() | added and not added & before["cells"].keys(),
          "leaf inventory")
    outputs, expected = {}, {}
    for driver, (parents, leaves) in plans.items():
        if driver == "rst_ni":
            port = after["ports"][driver]
            check(port["direction"] == "input", "reset direction")
            root, = port["bits"]
        else:
            inst, pin = driver.split("/")
            root, = cells[inst]["connections"][pin]
        def output(node):
            bit, = cells[PREFIX+node]["connections"]["X"]
            return bit

        for node, parent in parents.items():
            buf = cells[PREFIX+node]
            bit = output(node)
            check(type(bit) is int and bit not in outputs and buf["type"] == buffer and
                  buf["connections"] == {"A": [output(parent) if parent else root], "X": [bit]},
                  f"bad buffer {node}")
            outputs[bit] = root
        for sink, node in leaves.items():
            expected[sink] = output(node)
    check(not outputs.keys() & set(outputs.values()), "shorted root")
    # Yosys renumbers signals. Match every original port and pin bit in both directions.
    forward, reverse = {}, {}

    def compare(old, new):
        for a, b in zip(old, new, strict=True):
            if isinstance(a, str) or isinstance(b, str):
                check(a == b, "constant changed")
            else:
                check(b not in outputs and forward.setdefault(a, b) == b and
                      reverse.setdefault(b, a) == a, "connectivity changed")

    check(before["ports"].keys() == after["ports"].keys(), "port inventory")
    for name, port in before["ports"].items():
        other = after["ports"][name]
        check(port["direction"] == other["direction"], "port direction")
        compare(port["bits"], other["bits"])
    for name, cell in before["cells"].items():
        other = cells[name]
        pins = other["connections"]
        check(cell["type"] == other["type"] and cell.get("parameters") == other.get("parameters")
              and cell["connections"].keys() == pins.keys(), f"changed cell {name}")
        for pin, bits in cell["connections"].items():
            key = name + "/" + pin
            if key in expected:
                leaf = expected.pop(key)
                check(pins[pin] == [leaf], f"wrong leaf {key}")
                pins[pin] = [outputs[leaf]]
            compare(bits, pins[pin])
    check(not expected, "missing sinks")
    for name in added:
        del cells[name]

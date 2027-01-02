"""Build a bounded reset tree and four spatially grouped data trees."""
from collections import Counter
import json
import re
import subprocess
import sys

from build import HERE, digest
from connectivity import compare, read, require

sys.path.insert(0, str(HERE.parent/"r70"))
from repair import tree, verify, PREFIX, LIMIT

BUF = "sg13g2_buf_4"
RESET = "rst_ni"
CELL = re.compile(r"^  sg13g2_\w+ \\(\S+) +\(\n(.*?)^  \);", re.M | re.S)


def select(view):
    """Use actual global RC loads, restricting rewrites to scalar Q and inverter outputs."""
    text = (view/"async_max.rpt").read_text()
    cap = float(re.search(r"^\s*([\d.]+)\s+[\d.]+\s+[\d.]+\s+[\d.]+ [v^] rst_ni \(in\)", text, re.M)[1])
    values = {}
    for line in (view/"cap.rpt").read_text().splitlines():
        if "(VIOLATED)" not in line:
            continue
        pin, limit, load, _, _ = line.split()
        if re.fullmatch(r"__synth_logic\._u\d+(?:\.ff/Q|/Y)", pin) and float(load) > float(limit):
            values[pin] = float(load)
    require(cap > 0 and len(values) >= 4, "missing measured drivers")
    return {RESET: cap, **dict(sorted(values.items(), key=lambda p: (-p[1], p[0]))[:4])}


def morton(x, y):
    # Interleave coordinate bits so nearby loads tend to share a branch.
    return sum(((v >> i) & 1) << (2*i+j) for j, v in enumerate((x, y))
               for i in range(v.bit_length()))


def plan(graph, drivers, locations):
    roots = {}
    for driver in drivers:
        if driver == RESET:
            bit, = graph["ports"][RESET]["bits"]
        else:
            name, pin = driver.split("/")
            cell = graph["cells"][name]
            require((cell["type"], pin) in {("sg13g2_dfrbpq_1", "Q"), ("sg13g2_inv_1", "Y")},
                    "unexpected driver "+driver)
            bit, = cell["connections"][pin]
        require(type(bit) is int and bit not in roots, "aliased driver")
        roots[bit] = driver
    loads = {key: [] for key in drivers}
    for name, cell in graph["cells"].items():
        for pin, bits in cell["connections"].items():
            for bit in bits:
                driver = roots.get(bit)
                key = name+"/"+pin
                if driver is None or key == driver:
                    continue
                pins = {"RESET_B", "SET_B"} if driver == RESET else {"A", "B", "A0", "A1", "S"}
                require(len(bits) == 1 and pin in pins, "unexpected load "+key)
                loads[driver].append((locations[name], key))
    result = {}
    for i, (driver, sinks) in enumerate(loads.items()):
        # Fixed-width indices preserve spatial order in R70's first partition.
        order = {f"{k:08d}": pin for k, (_, pin) in enumerate(sorted(sinks))}
        parents, leaves = tree(f"dist{i}", order)
        result[driver] = parents, {order[k]: v for k, v in leaves.items()}
    return result


def rewrite(text, plans):
    require("r70_dist" not in text, "reserved distribution names")
    roots = {RESET: RESET}
    pending = {key: node for _, leaves in plans.values() for key, node in leaves.items()}

    def cell(match):
        name = match[1]
        def pin(m):
            key = name+"/"+m[1]
            if key in plans:
                roots[key] = m[2]
            if key in pending:
                return "."+m[1]+"("+pending.pop(key)+"_x)"
            return m[0]
        return re.sub(r"\.(\w+)\(([^()]+)\)", pin, match[0])

    text = CELL.sub(cell, text)
    require(not pending and roots.keys() == plans.keys(), "incomplete text rewrite")
    decl, instances = [], []
    for driver, (parents, _) in plans.items():
        for node, parent in parents.items():
            decl.append(f"  wire {node}_x;")
            source = parent+"_x" if parent else roots[driver]
            instances.append(f"  {BUF} \\{PREFIX}{node}  (.A({source}), .X({node}_x));")
    pos = text.index("  sg13g2_")
    return text[:pos] + "\n".join(decl+instances)+"\n" + text[pos:]


def candidate(src, folder):
    subprocess.run(["openroad", "-threads", "1", "-no_init", "-exit", HERE/"locations.tcl"],
                   cwd=src, check=True)
    coords = {}
    for line in (src/"locations.txt").read_text().splitlines():
        cell, x, y = line.split()
        coords[cell] = morton(int(x), int(y))
    drivers = select(src/"global-typ-open")
    graph = read(src/"flat.v")
    plans = plan(graph, drivers, coords)
    path = folder/"flat.v"
    path.write_text(rewrite(path.read_text(), plans))
    after = read(path)
    proof = compare(graph, after)
    verify(graph, after, plans, buffer=BUF)
    stats = {}
    for driver, (parents, leaves) in plans.items():
        counts = Counter([*parents.values(), *leaves.values()])
        require(max(counts.values()) <= LIMIT, "tree load limit")
        stats[driver] = dict(load_pf=drivers[driver], sinks=len(leaves), buffers=len(parents),
                             max_fanout=max(counts.values()), root_fanout=counts[None])
    record = dict(drivers=stats, proof=proof, original=digest(src/"flat.v"), candidate=digest(path),
                  locations=digest(src/"locations.txt"))
    (folder/"repair.json").write_text(json.dumps(record, indent=2)+"\n")

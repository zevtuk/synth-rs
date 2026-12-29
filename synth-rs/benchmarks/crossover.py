"""P2. Cross two popcount AIG producers with two area mappers."""
import argparse
from hashlib import sha256
import json
from pathlib import Path
import re
import shutil

import compare
import corpus
import run

# Stop before *any* ABC mapping. Merge duplicate ANDs before splitting the
# graph; ABC's AIGER reader would otherwise do this on only one branch.
SYNTH = ("read_liberty ../educational.lib; read_verilog src/cc_popcount.sv; synth -top cc_popcount; bitblast; "
         "const_prop; dce; hashing; aig; balance; rewrite; sweep; write_verilog origin.v; "
         "techmap 4; stat; equiv; write_verilog mapped.v")
YOSYS = "read_verilog -sv src/cc_popcount.sv; synth -top cc_popcount -noabc; "
EXPORT = "aigmap; opt_merge; clean; write_aiger -symbols graph.aig; write_aiger -ascii -symbols graph.aag"
RUST_MAP = ("read_liberty ../educational.lib; read_verilog graph.v; synth; bitblast; aig; "
            "write_verilog imported.v; techmap 4; stat; write_verilog mapped.v")
ABC_MAP = ("read_lib ../educational.lib; read_aiger graph.aig; print_stats; "
           "write_aiger -s imported.aig; map -a; print_stats; write_verilog gates.v")
CELLS = set("TIE0 TIE1 BUF INV AND2 NAND2 OR2 NOR2 XOR2 XNOR2 AND3 AOI21 OAI21 MUX2".split())


def graph(text, width):
    """Parse the symbol-bearing combinational AAG subset emitted by Yosys."""
    lines = iter(text.splitlines())
    kind, size, inputs, latches, outputs, count = next(lines).split()
    n, m = width, width.bit_length()
    if (kind, int(size), int(inputs), int(latches), int(outputs)) != (
            "aag", n + int(count), n, 0, m):
        raise ValueError("unexpected AAG interface")
    if [int(next(lines)) for _ in range(n)] != list(range(2, 2*n+1, 2)):
        raise ValueError("noncanonical input literals")
    roots = [int(next(lines)) for _ in range(m)]
    gates = {}
    for node in range(n + 1, int(size) + 1):
        lhs, a, b = map(int, next(lines).split())
        if lhs != 2*node or not (2 <= b < a < lhs) or a//2 == b//2:
            raise ValueError("invalid AND fanins")
        gates[node] = (a, b)
    symbols = []
    for line in lines:
        if line == "c":
            break
        symbols.append(line)
    expected = [f"i{i} data_i[{i}]" for i in range(n)] + [f"o{i} popcount_o[{i}]" for i in range(m)]
    if sorted(symbols) != sorted(expected) or any(not 2 <= r <= 2*int(size)+1 for r in roots):
        raise ValueError("unexpected AAG symbols or outputs")
    return gates, roots


def signature(gates, roots, width):
    # Merkle hashes anchor input positions, ignore AND operand order and
    # internal numbering, and retain edge polarity and output positions.
    nodes = {i: sha256(f"input {i}".encode()).digest() for i in range(1, width+1)}
    levels = dict.fromkeys(nodes, 0)

    def edge(lit):
        return bytes([lit & 1]) + nodes[lit//2]

    xor_patterns = 0
    for i, (a, b) in gates.items():
        nodes[i] = sha256(b"and" + b"".join(sorted((edge(a), edge(b))))).digest()
        levels[i] = 1 + max(levels[a//2], levels[b//2])
        # Recognize !(p&q) & !(!p&!q), including complemented p or q.
        if a & b & 1 and a//2 in gates and b//2 in gates:
            xor_patterns += {v ^ 1 for v in gates[a//2]} == set(gates[b//2])
    if len(set(nodes.values())) != len(nodes):
        raise ValueError("unmerged AND nodes")
    digest = sha256(b"".join(sorted(nodes.values())) + b"".join(map(edge, roots)))
    return dict(sha256=digest.hexdigest(), ands=len(gates), depth=max(levels[r//2] for r in roots),
                complemented=sum((a & 1)+(b & 1) for a, b in gates.values()) + sum(r & 1 for r in roots),
                xor_patterns=xor_patterns)


def render(gates, roots, width):
    def wire(lit):
        i = lit//2
        return ("~" if lit & 1 else "") + (f"data_i[{i-1}]" if i <= width else f"n{i}")

    lines = [header(width)]
    for node, (a, b) in gates.items():
        lines.append(f"wire n{node}; assign n{node} = {wire(a)} & {wire(b)};")
    lines.extend(f"assign popcount_o[{i}] = {wire(r)};" for i, r in enumerate(roots))
    return "\n".join(lines + ["endmodule", ""])


def header(width):
    return (f"module cc_popcount(input [{width-1}:0] data_i, "
            f"output [{width.bit_length()-1}:0] popcount_o);")


def wrapper(width):
    # ABC emits escaped scalar pin names. Bind by name, never declaration order.
    pins = [f".\\{name}[{i}] ({name}[{i}])" for name, n in
            (("data_i", width), ("popcount_o", width.bit_length())) for i in range(n)]
    return header(width) + "\ngraph dut(" + ", ".join(pins) + ");\nendmodule\n"


def invoke(folder, name, cmd):
    (folder / (name + ".json")).write_text(json.dumps(cmd, default=str))
    return run.run(folder, name + ".log", cmd, 180)


def native_control(folder, width, formal, proof):
    # Mapping before export/reimport controls for node-order-sensitive cut
    # pruning. Use the same reduced library, rather than comparing with P1.
    native = run.metrics((folder / "lower.log").read_text(), "cc_popcount")
    invoke(folder, "measure", ["yosys", "-p", compare.MEASURE])
    measured = compare.measurements(folder, width)
    if any(native[k] != measured[k] for k in ("area", "instances")):
        raise ValueError("native control measurement mismatch")
    return dict(**measured, **compare.verify(folder, width, formal, proof))


def lower(folder, producer, width, synth=SYNTH):
    script = YOSYS
    if producer == "synth-rs":
        invoke(folder, "lower", [compare.CLI, "-p", synth])
        script = "read_verilog origin.v; "
    invoke(folder, "export", ["yosys", "-p", script + EXPORT])
    gates, roots = graph((folder / "graph.aag").read_text(), width)
    if producer == "synth-rs":
        log = (folder / "lower.log").read_text()
        if not re.search(rf"^sweep: .* ANDs \d+ -> {len(gates)} .*proof Equivalent", log, re.M):
            raise ValueError("native export changed graph size or missing proof")
    return gates, roots


def mapping(folder, mapper, width, expected, formal, proof):
    if mapper == "synth-rs":
        elapsed = invoke(folder, "map", [compare.CLI, "-p", RUST_MAP])
        readback = "read_verilog imported.v; aigmap; clean"
        log = (folder / "map.log").read_text()
        for stage in ("bitblast", "aig", "cover", "techmap"):
            if not re.search(rf"^{stage}: .*proof Equivalent \(UNSAT\)", log, re.M):
                raise ValueError(f"missing {stage} proof")
    else:
        elapsed = invoke(folder, "map", ["yosys-abc", "-c", ABC_MAP])
        log = (folder / "map.log").read_text()
        if "14 cells (0 skipped" not in log or "Error:" in log:
            raise ValueError("ABC failed or skipped library cells")
        readback = "read_aiger imported.aig"
        (folder / "wrapper.v").write_text(wrapper(width))
        invoke(folder, "bundle", ["yosys", "-p",
            "read_liberty -lib ../educational.lib; read_verilog gates.v wrapper.v; "
            "hierarchy -check -top cc_popcount; flatten; clean; write_verilog -noexpr -noattr mapped.v"])
    invoke(folder, "readback", ["yosys", "-p", readback + "; write_aiger -ascii -symbols imported.aag"])
    actual = signature(*graph((folder / "imported.aag").read_text(), width), width)
    if actual != expected:
        raise ValueError(f"mapper input changed in {folder}: {actual} vs {expected}")
    invoke(folder, "measure", ["yosys", "-p", compare.MEASURE])
    stats = compare.measurements(folder, width)
    if stats["cells"].keys() - CELLS:
        raise ValueError("unexpected mapped cell")
    checks = compare.verify(folder, width, formal, proof)
    if mapper == "synth-rs":
        stats["pruned"] = "pruned true" in log
    return dict(**stats, **checks, mapper=mapper, map_command_ms=elapsed, imported=actual)


def effects(a, b, c, d):
    return dict(mapper_on_native=a-b, mapper_on_yosys=c-d,
                producer_with_rust=a-c, producer_with_abc=b-d, interaction=(a-b)-(c-d))


def prepare(out):
    out.mkdir(parents=True)
    manifest, files = corpus.load()
    case = next(c for c in manifest["cases"] if c["top"] == "cc_popcount")
    source = files[case["project"] + "/" + case["sources"][0]].decode()
    miters, proofs = compare.proof_commands(case)
    lib = run.ROOT / "examples/techlib"
    common = (lib / "educational.lib").read_text().split("  cell (HA)")[0] + "}\n"
    if set(re.findall(r"cell \((\w+)\)", common)) != CELLS:
        raise ValueError("unexpected educational library")
    (out / "educational.lib").write_text(common)
    shutil.copyfile(lib / "educational.v", out / "educational.v")
    report = dict(revision=run.output("git", "rev-parse", "HEAD"), cli_sha256=run.digest(compare.CLI),
                  library_sha256=run.digest(out / "educational.lib"), yosys=run.output("yosys", "-V"),
                  models_sha256=run.digest(out / "educational.v"),
                  iverilog=run.output("iverilog", "-V").splitlines()[0],
                  abc=run.output("yosys-abc", "-c", "version"), miters=miters, proofs=proofs, results=[])
    return source, miters, proofs, report


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("output", type=Path)
    parser.add_argument("--widths", nargs="+", type=int, choices=compare.WIDTHS, default=compare.WIDTHS)
    args = parser.parse_args()
    if len(set(args.widths)) != len(args.widths):
        parser.error("require distinct widths")
    out = args.output.resolve()
    source, miters, proofs, report = prepare(out)
    for width in args.widths:
        rtl = compare.specialize(source, width)
        rows = {}
        for producer, labels in (("synth-rs", "AB"), ("yosys", "CD")):
            origin = out / f"{width}-{producer}"
            (origin / "src").mkdir(parents=True)
            (origin / "src/cc_popcount.sv").write_text(rtl)
            gates, roots = lower(origin, producer, width)
            sig = signature(gates, roots, width)
            if producer == "synth-rs":
                control = native_control(origin, width, miters[producer], proofs[producer])
            for label, mapper in zip(labels, ("synth-rs", "abc")):
                folder = out / f"{width}-{label}"
                shutil.copytree(origin / "src", folder / "src")
                shutil.copyfile(origin / "graph.aig", folder / "graph.aig")
                (folder / "graph.v").write_text(render(gates, roots, width))
                row = mapping(folder, mapper, width, sig, miters[producer], proofs[producer])
                rows[label] = dict(producer=producer, graph=sig, **row)
                print(width, label, producer, mapper, row["area"], row["depth"], row["xor_xnor"], flush=True)
        if any(row["source_sha256"] != control["source_sha256"] for row in rows.values()):
            raise ValueError("different source files")
        deltas = {k: effects(*(rows[label][k] for label in "ABCD")) for k in ("area", "depth", "xor_xnor")}
        report["results"].append(dict(width=width, rows=rows, effects=deltas, native_control=control))
    (out / "report.json").write_text(json.dumps(report, indent=2) + "\n")


if __name__ == "__main__":
    main()

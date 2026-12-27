"""M14.1–2. Reproduce five blockers and check reset independence on upstream RTL."""
import json
import os
from pathlib import Path
import tempfile

import compat
import corpus
from corpus import require
import run

ROOT = compat.EVIDENCE.parent / "m14"
TARGETS = {"arbiter", "uart_tx", "axis_register", "axis_srl_fifo", "picorv32"}
# Additional state used only in the induction relation. Other control
# registers are already observable through the original module ports.
EXPOSE = {"arbiter": ["mask_reg"], "uart_tx": ["bit_cnt", "prescale_reg", "data_reg"],
          "axis_register": []}
SUCCESS = "SAT proof finished - no model found: SUCCESS!"
FAILURE = "SAT proof finished - model found: FAIL!"


def prepare(case):
    top = case["top"]
    script = [f"read_verilog -sv {' '.join(case['sources'])}", f"hierarchy -top {top}",
              "proc", "flatten", "write_json source.json", "setattr -unset init w:*",
              "select -assert-none a:init"]
    if EXPOSE[top]:
        script.append("expose " + " ".join("w:" + name for name in EXPOSE[top]))
    script.append("write_rtlil arbitrary.il")
    return ["yosys", "-Q", "-T", "-p", "; ".join(script)]


def wrapper(top, ports):
    """Share inputs only. Output equality is always part of the relation."""
    inputs = [name for name, p in ports.items() if p["direction"] == "input"]
    outputs = [name for name, p in ports.items() if p["direction"] == "output"]
    require(set(ports) == set(inputs + outputs + EXPOSE[top]) and outputs
            and {"clk", "rst"} <= set(inputs),
            "unexpected interface")
    signals = inputs + ["same", "related"]
    if top == "uart_tx":
        signals.append("data_equal")
    lines = [f"module pair({', '.join(signals)});", "output same, related;"]
    for name in inputs:
        lines.append(f"input [{ports[name]['width']-1}:0] {name};")
    for side in ("a", "b"):
        connections = [f".{s}({s})" for s in inputs]
        for name in outputs + EXPOSE[top]:
            # Widths for the three internal UART registers and arbiter mask
            # come from the flattened source in the caller.
            width = ports[name]["width"]
            require(width, name)
            lines.append(f"wire [{width-1}:0] {side}_{name};")
            connections.append(f".{name}({side}_{name})")
        lines.append(f"{top} {side}({', '.join(connections)});")
    lines.append("assign same = " + " && ".join(f"(a_{s} == b_{s})" for s in outputs) + ";")
    relation = "same"
    if top == "arbiter":
        relation += " && (a_mask_reg == b_mask_reg)"
    if top == "uart_tx":
        relation += (" && (a_bit_cnt == b_bit_cnt) && (a_prescale_reg == b_prescale_reg)"
                     " && ((a_bit_cnt == 0) || (a_data_reg == b_data_reg))")
    if top == "uart_tx":
        lines.extend(["output data_equal;", "assign data_equal = (a_data_reg == b_data_reg);"])
    lines.extend([f"assign related = {relation};", "endmodule"])
    return "\n".join(lines) + "\n"


def queries(top):
    # Only a counterexample to output equality can disqualify the interface.
    result = {"without_reset": ("-set-at 1 rst 0", "same", top == "arbiter")}
    if top == "axis_register":
        result["after_reset"] = ("-set-at 1 rst 1", "same", False)
    else:
        result["base"] = ("-set-at 1 rst 1", "related", True)
        result["step"] = ("-set-at 1 related 1", "related", True)
    if top == "uart_tx":
        result["unreset_data"] = ("-set-at 1 rst 1", "data_equal", False)
    return result


def command(assume, goal):
    return ["yosys", "-Q", "-T", "-p",
            "read_rtlil arbitrary.il; read_verilog pair.v; hierarchy -check -top pair; "
            "flatten; opt_clean; check -assert; select -assert-none a:init; "
            f"sat -seq 2 {assume} -prove {goal} 1 -prove-skip 1 -show-inputs -show-outputs "
            "-show-public"]


def verify(result, cmd, expected):
    require(result["command"] == cmd and result["exit_code"] == 0, "failed command " + result["stderr"][-300:])
    log = result["stdout"]
    require(log.count(SUCCESS) == int(expected) and log.count(FAILURE) == int(not expected)
            and log.count("No constraints for initial state found.") == 1
            and log.count("Import set-constraint for this timestep:") == 1
            and log.count("Setting up time step ") == 2
            and log.count("Import proof-constraint:") == 1, "missing or wrong SAT result")


def study(folder, case):
    top = case["top"]
    setup = compat.invoke(folder, prepare(case))
    require(setup["exit_code"] == 0, setup["stderr"])
    source = json.loads((folder / "source.json").read_bytes())["modules"][top]
    initialized = {k: v["attributes"]["init"] for k, v in source["netnames"].items()
                   if "init" in v["attributes"]}
    require(initialized, "no initialization found")
    ports = {k: dict(direction=v["direction"], width=len(v["bits"]))
             for k, v in source["ports"].items()}
    for name in EXPOSE[top]:
        ports[name] = dict(direction="internal", width=len(source["netnames"][name]["bits"]))
    text = wrapper(top, ports)
    (folder / "pair.v").write_text(text)
    results = {}
    for name, (assume, goal, expected) in queries(top).items():
        cmd = command(assume, goal)
        result = compat.invoke(folder, cmd)
        verify(result, cmd, expected)
        results[name] = result
        print(top, name, "UNSAT" if expected else "SAT")
    return dict(setup=setup, initialized=initialized, ports=ports, pair=text, queries=results)


def main():
    os.environ["LC_ALL"] = "C"
    manifest, files = corpus.load()
    baseline = json.loads((ROOT.parent / "m13/native.json").read_bytes())
    binary = compat.build()
    work = run.ROOT / "build"
    work.mkdir(exist_ok=True)
    work = Path(tempfile.mkdtemp(prefix="reset.", dir=work))
    print(work)
    report = dict(revision=run.output("git", "rev-parse", "HEAD"), yosys=run.output("yosys", "-V"),
                  manifest_sha256=run.digest(corpus.MANIFEST), cli_sha256=run.digest(binary),
                  runner_sha256=run.digest(Path(__file__)), timeout_s=corpus.TIMEOUT, cases={})
    for case in manifest["cases"]:
        top, key = case["top"], case["project"]
        if top not in TARGETS:
            continue
        folder = work / top
        for f in case["sources"] + manifest["projects"][key]["notices"]:
            path = folder / f
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_bytes(files[key + "/" + f])
        flow = "".join(f"read_verilog {s}; " for s in case["sources"]) + "synth -top " + top
        native = compat.invoke(folder, [os.path.relpath(binary, folder), "-p", flow])
        error = compat.diagnostic(native["stderr"])
        require(native["exit_code"] == 1 and error == baseline["cases"][top]["diagnostic"], top)
        print(top, error["message"])
        row = dict(inputs={f: run.digest(folder / f) for f in case["sources"]}, native=native)
        if top in EXPOSE:
            row["study"] = study(folder, case)
        report["cases"][top] = row
    (work / "reset.json").write_text(json.dumps(report, indent=2) + "\n")


if __name__ == "__main__":
    main()

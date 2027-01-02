"""Drive the same deterministic two-state vectors through source and structural RTL."""
from hashlib import sha256
from random import Random
import subprocess


def testbench(case):
    inputs, outputs = case["inputs"], case["outputs"]
    width = sum(inputs.values())
    clock = case.get("clock")
    rng = Random(75)
    if case["id"] == "uut_arrays02":
        # Write every address before observing. Alternate reads and collisions.
        vectors = [256 + 16*i + (15-i) for i in range(16)]
        vectors += [(i%2)*256 + 16*((i//2)%16) + rng.randrange(16) for i in range(96)]
        skip = 16
    elif width <= 8:
        vectors, skip = range(1 << width), 0
    else:
        vectors = [0, (1 << width)-1] + [1 << i for i in range(width)]
        vectors.extend(rng.getrandbits(width) for _ in range(128))
        skip = 0
    lines = ["module tb;"]
    if clock:
        lines.append(f"reg {clock} = 0;")
    for ports, kind in [(inputs, "reg"), (outputs, "wire")]:
        lines.extend(f"{kind} [{n-1}:0] {name};" for name, n in ports.items())
    lines.extend([case["top"]+" dut (.*);", "initial begin"])
    for i, v in enumerate(vectors):
        if inputs:
            lines.append("{" + ",".join(inputs) + f"}} = {width}'h{v:x};")
        if clock:
            lines.append(f"#1; {clock}=1; #1; {clock}=0;")
        lines.append("#1;")
        if i >= skip:
            lines.append('$display("VECTOR %b", {' + ",".join(outputs) + '});')
    lines += ["$finish;", "end", "endmodule"]
    return "\n".join(lines)+"\n", len(vectors)-skip


def simulate(case, folder, files, source=False):
    tb, count = testbench(case)
    (folder/"tb.sv").write_text(tb)
    prefix = "rtl" if source else "gates"
    # Several constructs are unsupported by Icarus 11.
    verilate = source and case["id"] in {
        "set_member", "unpack_stream", "cc_heaviside", "cc_onehot", "pop16",
        "prim_onehot_enc", "pcktest3", "axi_remap", "axi_response", "axi_increment",
    }
    if verilate:
        commands = [["verilator", "--binary", "--timing", "-j", "2", "-Wno-fatal",
                     "--top-module", "tb", *files, "tb.sv"], ["obj_dir/Vtb"]]
    else:
        commands = [["iverilog", "-g2012", "-s", "tb", "-o", prefix+".vvp", *files, "tb.sv"],
                    ["vvp", prefix+".vvp"]]
    with (folder/(prefix+".log")).open("w") as log:
        for cmd in commands:
            result = subprocess.run(cmd, cwd=folder, capture_output=True, text=True, timeout=180)
            log.write(result.stdout + result.stderr)
            if result.returncode:
                raise RuntimeError(f"{cmd[0]} failed in {folder}, see {prefix}.log")
    samples = [line[7:] for line in result.stdout.splitlines() if line.startswith("VECTOR ")]
    if len(samples) != count or any(len(s) != sum(case["outputs"].values())
                                    or set(s)-set("01") for s in samples):
        raise ValueError(f"incomplete or unknown output in {folder}/{prefix}.log")
    return {"vectors": count, "sha256": sha256("\n".join(samples).encode()).hexdigest()}

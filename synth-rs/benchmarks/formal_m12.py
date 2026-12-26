"""Independent two-state checks on the native M12 source and emitted netlist."""

# At SAT step 1 registers are independent and unconstrained. One transition
# per step. Compare from step skip+1 through depth, inclusive.
WINDOWS = {
    "cc_edge_propagator_tx": (10, 1, "-set-at 1 in_rst_ni 0"),
    "lfsr": (10, 1, "-set-at 1 in_rst 1"),
    "display_480p": (10, 1, "-set-at 1 in_rst_pix 1"),
    "uart_baud": (10, 1, "-set-at 1 in_rst 1"),
    "sqrt_int": (8, 5, "-set-at 1 in_start 1 " +
                 " ".join(f"-set-at {i} in_start 0" for i in range(2, 6))),
    "bitmap_addr": (4, 3, "-set in_bmpw 640"),
}


def command(case):
    top = case["top"]
    script = [f"read_verilog -sv {' '.join(case['sources'])}", f"rename {top} gold",
              "read_verilog -sv ../educational.v mapped.v", f"rename {top} gate",
              "proc", "miter -equiv -flatten gold gate miter", "hierarchy -top miter"]
    proof = "sat -verify -prove trigger 0"
    if case["kind"] == "seq":
        depth, skip, constraints = WINDOWS[top]
        proof += f" -seq {depth} -prove-skip {skip} {constraints}"
        if top == "cc_edge_propagator_tx":
            script.append("async2sync")
    script.extend(["opt", "check -assert", proof])
    return ["yosys", "-Q", "-T", "-p", "; ".join(script)]


def passed(result):
    return (result["exit_code"] == 0 and
            result["stdout"].count("SAT proof finished - no model found: SUCCESS!") == 1)

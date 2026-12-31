"""Build a synth-rs mapping target from the pinned IHP SG13G2 typical corner."""
from decimal import Decimal
import hashlib
from io import BytesIO
from pathlib import Path
import re
from zipfile import ZipFile

HERE = Path(__file__).resolve().parent
SHA256 = "e0c973628276c3141c28eb168bf6bc32849259c4c9c63e8da618c90baabf9505"
CORNER = "_typ_1p20V_25C.lib"
COMB = "and2_1 or2_1 nand2_1 nor2_1 xor2_1 xnor2_1 inv_1 buf_1 tiehi tielo".split()
BANKS = [(256, 22, 32), (256, 64, 64), (512, 16, 16)]


def sources():
    data = (HERE / "sg13g2.zip").read_bytes()
    if hashlib.sha256(data).hexdigest() != SHA256:
        raise ValueError("SG13G2 archive checksum mismatch")
    with ZipFile(BytesIO(data)) as z:
        return {Path(p).name: z.read(p).decode() for p in z.namelist()}


def area(block):
    return Decimal(re.search(r'\barea\s*:\s*([\d.]+)\s*;', block)[1])


def peak(block, table):
    """Largest Liberty table sample in ps. Keep negative constraints at zero."""
    values = re.findall(rf'\b(?:{table})\s*\([^)]*\)\s*\{{[^}}]*?values\s*\(([^)]*)\)', block)
    if not values:
        raise ValueError(f"missing {table} table")
    return max(Decimal(0), max(Decimal(n) for v in values for n in
                               re.findall(r'-?[0-9.]+(?:[eE][+-]?\d+)?', v)) * 1000)


def delay(block):
    return peak(block, "cell_rise|cell_fall")


def constraint(block, kind):
    arcs = re.split(r'\btiming\s*\(\s*\)\s*\{', block)[1:]
    return peak("\n".join(a for a in arcs if re.search(rf'timing_type\s*:\s*{kind}_', a)),
                "rise_constraint|fall_constraint")


def comb(name, cell):
    pins = []
    for pin, body in re.findall(r'^    pin \((\w+)\) \{(.*?)^    \}', cell, re.S | re.M):
        direction = re.search(r'direction : "(input|output)"', body)[1]
        func = ""
        if direction == "output":
            expr = re.search(r'function : "(.*?)";', body)[1]
            func = f' function : "{expr.replace("*", "&").replace("+", "|")}";'
        pins.append(f"    pin ({pin}) {{ direction : {direction};{func} }}")
    return f"  cell (sg13g2_{name}) {{\n    area : {area(cell)};\n" + "\n".join(pins) + "\n  }"


def register(cells, enable, reset):
    # The scan flop provides an asynchronous set. Disable its scan path.
    name = "IHP_DFF" + ("E" if enable else "") + reset
    ff = "sdfbbp_1" if reset == "SN" else "dfrbpq_1"
    cost = area(cells[ff])
    inputs = ["CK", "D"]
    logic = []
    state = "D"
    data = "D"
    if enable:
        inputs.append("EN")
        state = "(EN & D) | (!EN & IQ)"
        cost += area(cells["mux2_1"])
        logic += ["  wire next_d;", "  sg13g2_mux2_1 mux(.A0(Q),.A1(D),.S(EN),.X(next_d));"]
        data = "next_d"
    async_control = ""
    if reset:
        inputs.append("RN")
        attr = "preset" if reset == "SN" else "clear"
        async_control = f' {attr} : "!RN";'
    else:
        logic.append("  wire RN = 1'b1;")
    controls = ".RESET_B(RN)" if reset != "SN" else ".RESET_B(1'b1),.SET_B(RN),.SCE(1'b0),.SCD(1'b0),.Q_N()"
    logic.append(f"  sg13g2_{ff} ff(.CLK(CK),.D({data}),.Q(Q),{controls});")
    model = [f"module {name}(input {', '.join(inputs)}, output Q);", *logic, "endmodule"]
    pins = [f'    pin ({p}) {{ direction : input; }}' for p in inputs[1:]]
    lib = [f"  cell ({name}) {{", f"    area : {cost};",
           f'    ff (IQ, IQN) {{ clocked_on : "CK"; next_state : "{state}";{async_control} }}',
           "    pin (CK) { direction : input; clock : true; }", *pins,
           '    pin (Q) { direction : output; function : "IQ"; }', "  }"]
    return "\n".join(lib), "\n".join(model)


def bank(depth, width, physical, macro):
    ab = depth.bit_length() - 1
    def extend(pin):
        return pin if width == physical else f"{{{physical-width}'b0,{pin}}}"
    return f"""module IHP_RAM{depth}X{width}(input CK, CS, WR, input [{ab-1}:0] A,
    input [{width-1}:0] D, WM, output [{width-1}:0] q);
  wire [{physical-1}:0] out_data;
  wire read_en;
  sg13g2_inv_1 inv(.A(WR),.Y(read_en));
  {macro} ram(
    .A_CLK(CK),.A_MEN(CS),.A_WEN(WR),.A_REN(read_en),.A_ADDR(A),
    .A_DIN({extend('D')}),.A_BM({extend('WM')}),.A_DOUT(out_data),.A_DLY(1'b1),
    .A_BIST_CLK(1'b0),.A_BIST_EN(1'b0),.A_BIST_MEN(1'b0),.A_BIST_WEN(1'b0),
    .A_BIST_REN(1'b0),.A_BIST_ADDR({ab}'b0),.A_BIST_DIN({physical}'b0),.A_BIST_BM({physical}'b0));
  assign q = out_data[{width-1}:0];
endmodule"""


def functional(text):
    # Icarus ignores specify timing checks and leaves their delayed outputs floating.
    def connect(match):
        return match[0] + "".join(f"\n  assign {p} = {p[8:]};" for p in match[1].split(", "))
    text = re.sub(r'\bspecify\b.*?\bendspecify\b', '', text, flags=re.S)
    return "// Modified by synth-rs for zero-delay simulation.\n" + re.sub(
        r'wire (delayed_\w+(?:, delayed_\w+)*);', connect, text)


def build(folder):
    src = sources()
    folder.mkdir(parents=True, exist_ok=True)
    std = src["sg13g2_stdcell" + CORNER]
    cells = dict(re.findall(r'^  cell \(sg13g2_(\w+)\) \{(.*?)^  \}', std, re.M | re.S))
    lib = ["library (sg13g2) {", *(comb(n, cells[n]) for n in COMB)]
    models = [src["sg13g2_udp.v"], functional(src["sg13g2_stdcell.v"])]
    wrappers = []
    for reset in ("", "RN", "SN"):
        for enabled in (False, True):
            description, module = register(cells, enabled, reset)
            lib.append(description)
            wrappers.append(module)
    wrappers.append("""module IHP_LATN(input GN,D, output Q);
  sg13g2_dllrq_1 latch(.GATE_N(GN),.D(D),.RESET_B(1'b1),.Q(Q));
endmodule
module IHP_ICGQ(input CK,EN, output EQ,GCK);
  IHP_LATN hold_en(.GN(CK),.D(EN),.Q(EQ));
  sg13g2_and2_1 gate(.A(CK),.B(EQ),.X(GCK));
endmodule""")
    lines = []
    def storage(kind, name, cell, pins, extra_area=0, extra_delay=0, extra_setup=0):
        lines.append(f"{kind} {name} {area(cell)+extra_area} {delay(cell)+extra_delay} "
                     f"{constraint(cell,'setup')+extra_setup} {constraint(cell,'hold')} {pins}")
    storage("latch_high", "sg13g2_dlhq_1", cells["dlhq_1"], "GATE D Q")
    storage("latch_low", "IHP_LATN", cells["dllrq_1"], "GN D Q")
    gate = cells["and2_1"]
    storage("icg_low_and", "IHP_ICGQ", cells["dllrq_1"], "CK EN EQ GCK", area(gate), delay(gate))
    models += ["`define FUNCTIONAL", src["RM_IHPSG13_1P_core_behavioral_bm_bist.v"]]
    inv = cells["inv_1"]
    for depth, width, physical in BANKS:
        macro = f"RM_IHPSG13_1P_{depth}x{physical}_c2_bm_bist"
        models.append(src[macro+".v"])
        wrappers.append(bank(depth, width, physical, macro))
        storage(f"sync_bitmask_{depth}x{width}", f"IHP_RAM{depth}X{width}", src[macro+CORNER],
                "CK CS WR A D WM q", area(inv), extra_setup=delay(inv))
    (folder / "sg13g2.lib").write_text("\n".join(lib + ["}", ""]))
    (folder / "storage.cells").write_text("\n".join(lines)+"\n")
    (folder / "models.v").write_text("\n".join(models + ["`undef FUNCTIONAL", ""]))
    (folder / "bindings.v").write_text("\n".join(wrappers)+"\n")
    (folder / "IHP-LICENSE").write_text(src["LICENSE"])


if __name__ == "__main__":
    import sys
    build(Path(sys.argv[1]))

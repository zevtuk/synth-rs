"""Build instruction memory and a trace from a mnemonic-level architectural model."""
from random import Random

MASK = (1 << 32) - 1
ALU = "add sll slt sltu xor srl or and".split()
IMM = [name + "i" for name in ALU]
IMM[3] = "sltiu"
LOAD = dict(lb=0, lh=1, lw=2, lbu=4, lhu=5)
STORE = dict(sb=0, sh=1, sw=2)
BRANCH = dict(beq=0, bne=1, blt=4, bge=5, bltu=6, bgeu=7)


def encode(op, rd, rs, arg):
    # Stores and conditional branches use the first field for rs2.
    i = arg & 4095
    base = (rs << 15) | (rd << 7)
    if op in ALU + ["sub", "sra"]:
        f = ALU.index(dict(sub="add", sra="srl").get(op, op))
        return 0x33 | base | f << 12 | arg << 20 | int(op in ("sub", "sra")) << 30
    if op in IMM + ["srai"]:
        f = 5 if op == "srai" else IMM.index(op)
        return 0x13 | base | f << 12 | i << 20 | int(op == "srai") << 30
    if op in LOAD or op == "jalr":
        return (0x67 if op == "jalr" else 3 | LOAD[op] << 12) | base | i << 20
    if op in STORE:
        return 0x23 | STORE[op] << 12 | rs << 15 | rd << 20 | (i & 31) << 7 | (i >> 5) << 25
    if op in BRANCH:
        return (0x63 | BRANCH[op] << 12 | rs << 15 | rd << 20 | (arg & 0x1000) << 19 |
                (arg & 0x800) >> 4 | (arg & 0x7e0) << 20 | (arg & 30) << 7)
    if op == "jal":
        return (0x6f | rd << 7 | (arg & 0x100000) << 11 | (arg & 2046) << 20 |
                (arg & 2048) << 9 | (arg & 0xff000))
    if op in ("lui", "auipc"):
        return (0x37 if op == "lui" else 0x17) | rd << 7 | arg << 12
    return dict(fence=0x0ff0000f, ecall=0x73, ebreak=0x100073, illegal=0xffffffff)[op]


def program():
    code = []

    def emit(op, rd=0, rs=0, arg=0):
        code.append((op, rd, rs, arg))

    emit("addi", 0, 0, 42)
    emit("addi", 1, 0, -1)
    emit("addi", 2, 0, 1)
    emit("lui", 3, 0, 0x80018)
    emit("auipc", 4, 0, 0xfffff)
    emit("addi", 5, 0, 5)
    emit("add", 6, 6, 5)
    emit("addi", 5, 5, -1)
    emit("bne", 0, 5, -8)
    for op in BRANCH:
        for first, other in ((1, 1), (1, 2), (2, 1)):
            emit(op, other, first, 8)
            emit("addi", 7, 7, 1)
    emit("jal", 8, 0, 8)
    emit("illegal")
    emit("jalr", 9, 8, 13)
    emit("illegal")
    emit("sw", 3, 0, 0)
    emit("sb", 1, 0, 1)
    emit("sh", 3, 0, 2)
    for j, op in enumerate(LOAD):
        emit(op, 10+j, 0, [1, 2, 0, 3, 2][j])
    emit("addi", 15, 0, 8)
    emit("sw", 3, 15, -4)
    emit("lw", 14, 15, -4)
    emit("fence")
    rng = Random(30)
    for r in range(1,32):
        emit("lui", r, 0, rng.randrange(1 << 20))
    for _ in range(8):
        for op in ALU + ["sub", "sra"] + IMM + ["srai"]:
            arg = rng.randrange(-2048,2048) if op in IMM and op not in ("slli","srli") else rng.randrange(32)
            emit(op, rng.randrange(1,32), rng.randrange(32), arg)
    for r in range(32):
        emit("sw", r, 0, 4*r)
    emit("ebreak")
    return code


def signed(x):
    return x - (1 << 32) if x >> 31 else x


def trace():
    regs, mem, pc = [0]*32, bytearray(128), 0
    code = program()
    covered = set()
    outcomes = set()
    for _ in range(500):
        op, rd, rs, arg = code[pc//4]
        covered.add(op)
        insn = encode(op, rd, rs, arg)
        a, b = regs[rs], regs[rd]
        dest, value, nxt = rd, 0, pc+4
        read = addr = mask = data = load = trap = 0
        if op in ALU + ["sub","sra"] + IMM + ["srai"]:
            name = op
            if op in IMM + ["srai"]:
                name = "sra" if op == "srai" else ALU[IMM.index(op)]
                b = arg & MASK
            else:
                b = regs[arg]
            sh = b % 32
            value = dict(add=a+b, sub=a-b, sll=a<<sh, srl=a>>sh, sra=signed(a)>>sh,
                         slt=int(signed(a)<signed(b)), sltu=int(a<b), xor=a^b,
                         **{"or":a|b, "and":a&b})[name]
        elif op in BRANCH:
            dest = 0
            if dict(beq=a==b, bne=a!=b, blt=signed(a)<signed(b), bge=signed(a)>=signed(b),
                    bltu=a<b, bgeu=a>=b)[op]:
                nxt = pc+arg
        elif op in ("jal","jalr"):
            value, nxt = pc+4, pc+arg if op=="jal" else (a+arg)&~1
        elif op in ("lui","auipc"):
            value = (arg<<12) + (pc if op=="auipc" else 0)
        elif op in LOAD or op in STORE:
            addr = (a+arg)&MASK
            width = {"b":1,"h":2,"w":4}[op[1]]
            start = addr & ~3
            read = int.from_bytes(mem[start:start+4], "little")
            if op in LOAD:
                load = 1
                value = int.from_bytes(mem[addr:addr+width], "little", signed=not op.endswith("u"))
            else:
                dest = 0
                data = b << (8*(addr%4)) & MASK
                mask = ((1<<width)-1) << (addr%4)
                mem[addr:addr+width] = b.to_bytes(4, "little")[:width]
        elif op == "ebreak":
            trap, nxt = 1, pc
        elif op != "fence":
            raise ValueError((pc,op))
        value &= MASK
        if dest:
            regs[dest] = value
        if op in BRANCH:
            outcomes.add((op, nxt != pc+4))
        yield pc, insn, read, nxt, dest, value, load, addr, mask, data, trap
        pc = nxt
        if trap:
            break
    else:
        raise ValueError("program failed to terminate")
    if len(covered) != 39 or len(outcomes) != 12 or regs[0] != 0:
        raise ValueError(covered)
    # The host holds PC and injects independent faulting instructions.
    for instruction in [("ecall",0,0,0), ("illegal",0,0,0), ("jal",1,0,2),
                        ("lw",1,0,2), ("sh",1,0,1), ("beq",0,0,2)]:
        yield pc, encode(*instruction), 0, pc, 0, 0, 0, 0, 0, 0, 1


def write(path):
    rows = list(trace())
    path.write_text("".join(" ".join(f"{v:x}" for v in row)+"\n" for row in rows))
    return len(rows)

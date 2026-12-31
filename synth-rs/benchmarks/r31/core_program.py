"""Seeded RV32 programs, bus schedules and independent trace checks for Ibex."""
from dataclasses import dataclass
from random import Random

SEEDS = (45, 1045, 2045, 3045)
MASK = (1 << 32) - 1

# funct7, funct3 and the arithmetic result before truncation to XLEN.
OPS = (
    (0, 0, lambda a, b: a + b),
    (32, 0, lambda a, b: a - b),
    (1, 0, lambda a, b: a * b),
    (0, 1, lambda a, b: a << (b & 31)),
    (0, 4, lambda a, b: a ^ b),
    (0, 5, lambda a, b: a >> (b & 31)),
    (32, 5, lambda a, b: (a if a < 1 << 31 else a - (1 << 32)) >> (b & 31)),
    (0, 6, lambda a, b: a | b),
    (0, 7, lambda a, b: a & b),
)


@dataclass
class Program:
    words: list[int]
    schedule: list[int]
    writes: list[tuple[int, int]]
    transfers: list[tuple[int, int, int]]
    timers: tuple[int, int]
    rv32e: bool
    pmp: bool
    no_m: bool

    def save(self, work):
        (work / "program.hex").write_text("".join(f"{word:08x}\n" for word in self.words))
        (work / "schedule.hex").write_text("".join(f"{byte:02x}\n" for byte in self.schedule))


def generate(seed, samples, *, rv32e=False, pmp=False, no_m=False, rv32b=0,
             single_m=False, hpm=False, dummy=False, secure=False, icache=False):
    rng = Random(seed)
    # The driver supplies the boot code and handler. The program starts at 0x90.
    words = [0x13] * (0x90 // 4)
    writes, transfers = [], []
    memory = {}
    control = (0x100 if icache else 0) | (2 if secure else 0)
    if secure:
        words.extend([0x7c015073, 0x7c0026f3])  # enable data-independent timing, read back
        writes.append((13, control))  # cache key valid when present
    if dummy:
        words.extend([
            0x03500613,  # addi x12,x0,0x35
            0x7c161073,  # csrw secureseed,x12
            0x03c00613,  # mask 7, enable insertion
            0x7c062073,  # csrs cpuctrlsts,x12 preserves data-independent timing
            0x7c0026f3,  # csrr x13,cpuctrlsts
        ])
        writes.extend([(12, 0x35), (12, 0x3c), (13, control | 0x3c)])
    if hpm:
        # Start the 40-bit load counter one increment below the low-word carry.
        words.extend([0xfff00613, 0xb0561073])  # x12=-1, csrw mhpmcounter5,x12
        writes.append((12, MASK))
    ops = tuple(op for op in OPS if not no_m or op[0] != 1)
    for address in rng.sample(range(0, 64, 4), 9):
        a, b = rng.randrange(-2048, 2048), rng.randrange(1, 2048)
        for rd, value in [(1, a), (2, b)]:
            words.append((value & 0xfff) << 20 | rd << 7 | 0x13)  # addi
            writes.append((rd, value & MASK))
        # Each instruction consumes the preceding result. x2 supplies
        # the second operand and the low five bits of each shift count.
        result, rs = a & MASK, 1
        for f7, f3, op in rng.sample(ops, rng.randint(3, 6)):
            words.append(f7 << 25 | 2 << 20 | rs << 15 | f3 << 12 | 3 << 7 | 0x33)
            result, rs = op(result, b) & MASK, 3
            writes.append((3, result))
        words.append((address >> 5) << 25 | 3 << 20 | 2 << 12 | (address & 31) << 7 | 0x23)
        transfers.append((1, address, result))
        memory[address] = result

    signature = 0
    for address in rng.sample(list(memory), len(memory)):
        value = memory[address]
        words.append(address << 20 | 2 << 12 | 6 << 7 | 3)  # lw x6,offset(x0)
        transfers.append((0, address, value))
        writes.append((6, value))
        if rng.getrandbits(1):
            words.extend([0x00630463, 0x00100393])  # beq x6,x6,+8 skips x7 write
        else:
            words.append(0x00631463)  # bne x6,x6,+8 must fall through to xor
        words.append(0x00654533)  # xor x10,x10,x6
        signature ^= value
        writes.append((10, signature))
    if dummy:
        words.extend([0x7c015073 if secure else 0x7c001073, 0x7c0026f3])  # disable insertion, read back cpuctrlsts
        writes.append((13, control))
    if single_m:
        # Distinguish all four multiply opcodes with negative operands.
        words.extend([0xffe00613, 0xffd00693])  # x12=-2, x13=-3
        writes.extend([(12, MASK - 1), (13, MASK - 2)])
        for funct3, (lhs, rhs, shift) in enumerate([
                (-2, -3, 0), (-2, -3, 32), (-2, MASK - 2, 32), (MASK - 1, MASK - 2, 32)]):
            words.append(1 << 25 | 13 << 20 | 12 << 15 | funct3 << 12 | 14 << 7 | 0x33)
            writes.append((14, ((lhs * rhs) >> shift) & MASK))
    if hpm:
        # Inhibit the event counters, then load again. This load must
        # return data without incrementing mhpmcounter5.
        stores = sum(store for store, _, _ in transfers)
        loads = len(transfers) - stores
        address = min(memory)
        words.extend([0x32061073, address << 20 | 0x02303])  # csrw mcountinhibit,x12 then lw x6
        transfers.append((0, address, memory[address]))
        writes.append((6, memory[address]))
        # Read load count low/high and store count low into x13.
        words.extend([0xb05026f3, 0xb85026f3, 0xb06026f3])
        writes.extend([(13, (MASK + loads) & MASK), (13, (MASK + loads) >> 32), (13, stores)])
        # Only eight bits of the high CSR are implemented at width 40.
        for counter in (3, 4):
            csr = (0xb80 + counter) << 20
            words.extend([csr | 0x61073, csr | 0x026f3])  # csrw from x12, csrr into x13
            writes.append((13, 0xff))
    if rv32b:
        # Exercise the ALU prefix sums and zero masks, including a zero operand.
        words.append(0x2f000613)  # addi x12,x0,0x2f0
        writes.append((12, 0x2f0))
        for rs, counts in [(12, (22, 4, 5)), (0, (32, 32, 0))]:
            for op, count in enumerate(counts):  # clz, ctz, cpop
                words.append((0x600 + op) << 20 | rs << 15 | 1 << 12 | 13 << 7 | 0x13)
                writes.append((13, count))
        if rv32b == 2:
            words.extend([0x00300713, 0x0ae616b3])  # addi x14,x0,3 then clmul x13,x12,x14
            writes.extend([(14, 3), (13, 0x2f0 ^ (0x2f0 << 1))])
    if pmp:
        # Lock a four-byte region at 0x40 with all access denied, even in M mode.
        words.extend([
            0x3b085073,  # csrrwi x0,pmpaddr0,16
            0x09000613,  # addi x12,x0,0x90 (L | NA4)
            0x3a061073,  # csrw pmpcfg0,x12
            0x3a0026f3,  # csrr x13,pmpcfg0
        ])
        writes.extend([(12, 0x90), (13, 0x90)])
    if icache:
        # Enable after startup invalidation. Revisit the same two instructions.
        # Set the cache bit without clearing data-independent timing.
        words.extend([0x7c00e073, 0x7c0026f3, 0x00800713, 0xfff70713, 0xfe071ee3])
        writes.append((13, control | 1))  # key valid and cache enabled
        writes.extend((14, n) for n in range(8, -1, -1))
    words.append(0x00100593)  # completion marker x11
    if pmp:
        words.append(0x04002703)  # lw x14,64(x0) must trap before bus access
    if no_m:
        words.append(0x02208733)  # mul x14,x1,x2 must trap without the M extension
    if rv32e:
        words.append(0x00100813)  # addi x16,x0,1 must trap with a 16-register file
    # Keep the speculative instruction after the PMP trap free of predicted JALs.
    words.append(0x00000013 if pmp and icache else 0x0000006f)
    writes.append((11, 1))
    words.extend([0x13] * (256 - len(words)))

    timers = (rng.randrange(60, 130), rng.randrange(235, 300))
    schedule = []
    for cycle in range(samples):
        pending = sum(cycle >= t for t in timers)
        permits = (rng.randrange(4) != 0) << 1 | (rng.randrange(3) != 0)
        schedule.append(pending << 6 | rng.randrange(16) << 2 | permits)
    return Program(words, schedule, writes, transfers, timers, rv32e, pmp, no_m)


def check_bus(program, rows, bus, permit, shift):
    due = None
    delays = set()
    for cycle, row in enumerate(rows):
        valid = row[bus + "_rvalid_i"]
        if valid != (cycle == due):
            raise ValueError(f"{bus} cycle {cycle} response valid={valid}, due={due}")
        if valid:
            due = None
        grant = (row["rst_ni"] and row[bus + "_req_o"] and due is None
                 and bool(program.schedule[cycle] & permit))
        if row[bus + "_gnt_i"] != grant:
            raise ValueError(f"{bus} cycle {cycle} invalid grant")
        if grant:
            delay = 1 + ((program.schedule[cycle] >> shift) & 3)
            delays.add(delay)
            due = cycle + delay
    # Instruction fetches can still be outstanding when sampling ends.
    if len(delays) < 2 or (bus == "data" and due is not None):
        raise ValueError(f"{bus} insufficient completed transfers, delays={delays}, due={due}")
    return sorted(delays)


def check_program(program, rows):
    if len(rows) != len(program.schedule):
        raise ValueError("incomplete seeded trace")
    delays = [check_bus(program, rows, "instr", 2, 4), check_bus(program, rows, "data", 1, 2)]
    writes, transfers, interrupts = [], [], []
    for cycle, row in enumerate(rows):
        pending = sum(cycle >= t for t in program.timers) > len(interrupts)
        if row["irq_timer_i"] != pending:
            raise ValueError(f"cycle {cycle} unexpected timer request")
        if row["rf_we_wb_o"]:
            rd, value = row["rf_waddr_wb_o"], row["rf_wdata_wb_ecc_o"]
            if rd == 9:
                interrupts.append((cycle, value))
            elif rd not in (0, 8):  # hardwired zero and boot code scratch
                writes.append((rd, value))
        if row["data_gnt_i"]:
            if row["data_be_o"] != 15:
                raise ValueError(f"cycle {cycle} incomplete word transfer")
            store = row["data_we_o"]
            due = cycle + 1 + ((program.schedule[cycle] >> 2) & 3)
            value = row["data_wdata_o"] if store else rows[due]["data_rdata_i"]
            transfers.append((store, row["data_addr_o"], value))
    if (len(interrupts) != 2 or [v for _, v in interrupts] != [1, 2]
            or not program.timers[0] <= interrupts[0][0] < program.timers[1] <= interrupts[1][0]):
        raise ValueError(("timer schedule and handler writes", program.timers, interrupts))
    for name, expected, actual in [("register", program.writes, writes),
                                   ("memory", program.transfers, transfers)]:
        if len(expected) != len(actual):
            raise ValueError(f"{name} expected {len(expected)} events, got {len(actual)}")
        for i, (a, b) in enumerate(zip(expected, actual)):
            if a != b:
                raise ValueError(f"{name} event {i} expected {a}, got {b}")
    if program.rv32e or program.pmp or program.no_m:
        done = next(i for i, r in enumerate(rows) if r["rf_we_wb_o"] and r["rf_waddr_wb_o"] == 11)
        if not any(r["instr_gnt_i"] and r["instr_addr_o"] == 0 for r in rows[done+1:]):
            raise ValueError("missing exception vector fetch after completion marker")
        if program.pmp and any(r["data_req_o"] for r in rows[done+1:]):
            raise ValueError("PMP denied load reached the data bus")
    print("PASS ibex_core program", len(writes), "writes", len(transfers), "transfers",
          "timers", program.timers, "instruction/data delays", delays, flush=True)

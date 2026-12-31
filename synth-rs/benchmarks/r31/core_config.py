"""Pinned Ibex parameters and state counts for the core matrix."""
from dataclasses import dataclass


@dataclass(frozen=True)
class CoreConfig:
    parameters: tuple[tuple[str, int], ...]
    word_dffs: int
    registers: int
    unreset: int
    case_reset: bool = True
    samples: int = 512

    @property
    def ecc_bits(self):
        # Extra check bits per write port. Each has two corresponding read ports.
        params = dict(self.parameters)
        # MemDataWidth defaults to 39 when MemECC is enabled.
        return 7 * params.get("MemECC", 0) + sum(params.get(key, width) - width for key, width in (
            ("RegFileDataWidth", 32), ("RegFileCapEccWidth", 35),
            ("TagSizeECC", 22), ("LineSizeECC", 64)))

    def options(self):
        return "".join(f" -P {key}={value}" for key, value in self.parameters)

    def bindings(self):
        if not self.parameters:
            return ""
        pins = []
        for key, value in self.parameters:
            if key in ("RV32M", "RV32B"):
                literal = f"ibex_pkg::{key.lower()}_e'({value})"
            elif key == "MHPMCounterNum" or key.endswith(("Width", "SizeECC")):
                literal = str(value)
            else:
                literal = f"1'b{value}"
            pins.append(f".{key}({literal})")
        return " #(" + ", ".join(pins) + ")"


SECURE = (("SecureIbex", 1),)
MEM_ECC = (("MemECC", 1),)
RF_ECC = (("RegFileECC", 1), ("RegFileDataWidth", 39), ("RegFileCapEccWidth", 42))
ICACHE_ECC = (("ICache", 1), ("ICacheECC", 1), ("BusSizeECC", 39),
              ("TagSizeECC", 28), ("LineSizeECC", 78))

SECURE_ECC = SECURE + MEM_ECC + RF_ECC + ICACHE_ECC
SECURE_PIPELINE = SECURE_ECC + (("PMPEnable", 1), ("DummyInstructions", 1), ("WritebackStage", 1))

DEFAULT = CoreConfig((), 90, 1162, 336)
CONFIGS = {
    "default": DEFAULT,
    "branch-target": CoreConfig((("BranchTargetALU", 1),), 89, 1161, 336),
    "predictor": CoreConfig((("BranchPredictor", 1),), 95, 1229, 402),
    "pmp": CoreConfig((("PMPEnable", 1),), 99, 1317, 336),
    "balanced-b": CoreConfig((("RV32B", 1),), 90, 1162, 336),
    "full-b": CoreConfig((("RV32B", 2),), 90, 1162, 336),
    "rv32e": CoreConfig((("RV32E", 1),), 90, 1162, 336),
    "no-m": CoreConfig((("RV32M", 0),), 84, 1087, 336, case_reset=False),
    "dummy": CoreConfig((("DummyInstructions", 1),), 94, 1232, 336),
    "secure": CoreConfig(SECURE, 92, 1164, 336),
    "icache": CoreConfig((("ICache", 1),), 156, 1547, 639),
    "mem-ecc": CoreConfig(MEM_ECC, 92, 1195, 336),
    "rf-ecc": CoreConfig(RF_ECC, 90, 1162, 336),
    "icache-ecc": CoreConfig(ICACHE_ECC, 160, 1566, 657),
    "secure-ecc": CoreConfig(SECURE_ECC, 164, 1601, 657),
    "secure-pipeline": CoreConfig(SECURE_PIPELINE + (("BranchPredictor", 1),),
                                  198, 2041, 869, samples=768),
    "secure-target": CoreConfig(SECURE_PIPELINE + (("BranchPredictor", 0), ("BranchTargetALU", 1)),
                                193, 1974, 803, samples=768),
    "single-m": CoreConfig((("RV32M", 3),), 90, 1161, 336),
    "hpm": CoreConfig((("MHPMCounterNum", 4),), 94, 1330, 336),
    "trigger": CoreConfig((("DbgTriggerEn", 1),), 93, 1196, 336),
    "slow-m": CoreConfig((("RV32M", 1),), 89, 1162, 336),
    "reset-all": CoreConfig((("ResetAll", 1),), 90, 1162, 0),
    "writeback": CoreConfig((("WritebackStage", 1),), 105, 1309, 481),
    "writeback-target": CoreConfig((("BranchTargetALU", 1), ("WritebackStage", 1)), 104, 1308, 481),
}

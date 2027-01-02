"""Check release evidence independently of the matrix's configurable expectations."""
from hashlib import sha256
from pathlib import Path
import json
import re
import sys
from index import render

ROOT = Path(__file__).resolve().parents[1]
PINS = {
    "r12/matrix.json": "d542b10510f71d3acb421c0bd99e774e8599bcb622052c962f70c25137399952",
    "r25/manifest.json": "2c9b80aa66aaa1c58af1bdccfba2b81bdaf404d61febcb75398248c90ab733dd",
}
REQUIRED = {"channels","wiring","store","rom","domains","decode",
            "datapath","interconnect_top","fifo","subsystem"}


def require(ok, message):
    if not ok:
        raise SystemExit(message)


def audit(mode, folder):
    require(mode in {"native","slang"}, "unknown frontend")
    for relative, digest in PINS.items():
        require(sha256((ROOT / relative).read_bytes()).hexdigest() == digest,
                f"sv2-1.0 scope or source pins changed in {relative}")
    require(render() == (ROOT / "r26/compatibility.md").read_text(), "stale compatibility index")
    matrix = json.loads((ROOT / "r12/matrix.json").read_text())
    results = json.loads((folder / "results.json").read_text())
    cases = (folder / "cases.txt").read_text().splitlines()
    tests = (folder / "tests.txt").read_text()
    parity = (folder / "parity.txt").read_text()
    require("memory native UNSAT" in parity, "missing memory parity")
    frontends = ["native","slang"] if mode == "slang" else ["native"]
    expected = {}
    for row in matrix["rows"]:
        require(row["fixture"], f"untested {row['id']}")
        for frontend in frontends:
            result = row["expected"]
            expected[row["id"],frontend] = result[frontend] if isinstance(result,dict) else result
    require(len(results)==len(expected)==37*len(frontends), "missing matrix rows")
    for item in results:
        key = (item["id"],item["frontend"])
        goal = expected.pop(key,None)
        require(goal and item["actual"] == goal == item["expected"], f"unexpected result {key}")
        stages = item["stages"]
        if goal == "pass":
            for stage in ("elaboration","import","validation","lowering","mapping","simulation","proof"):
                value = "n/a" if stage=="import" and key[1]=="native" else "pass"
                require(stages.get(stage)==value,f"missing {stage} evidence for {key}")
        else:
            stage, code = goal.split(":")
            require(stages.get(stage)==code,f"wrong negative control {key}")
    for frontend in frontends:
        for top in REQUIRED if frontend=="slang" else {"domains"}:
            line = f"PASS {frontend} {top} source word bit mapped"
            require(cases.count(line)==1, f"missing or duplicate execution of {line}")
            index = cases.index(line)
            require(any(s.startswith("techmap:") and "Equivalent (UNSAT)" in s
                        for s in cases[index+1:index+5]), f"missing proof for {top}")
    summaries = re.findall(r"test result: ok\. (\d+) passed; (\d+) failed; (\d+) ignored;",tests)
    count = sum(int(n) for n,_,_ in summaries)
    require(count >= (426 if mode=="slang" else 383), "lost regression coverage")
    require(all(failed==ignored=="0" for _,failed,ignored in summaries), "failed or skipped tests")
    if mode=="slang":
        for test in ("event_schedule","negative_inventory","row_lane_and_read_port_miter",
                     "rom_image_and_malformed_inputs","channels","decoder","wiring","domains"):
            require(f"test {test} ... ok" in tests, f"missing {test}")
        require(parity == (ROOT / "r11/results.txt").read_text(), "parity transcript changed")
    print(f"sv2-1.0 {mode} verified {len(results)} outcomes and {count} tests")


if __name__ == "__main__":
    audit(sys.argv[1], Path(sys.argv[2]))

"""Render the published compatibility table from the inventory and stage report."""
from pathlib import Path
import json
import re

HERE = Path(__file__).resolve().parent
BASE = HERE.parent / "r12"
SPEC = "../../../docs/synth-rs/IR_SPEC.md"


def fixture(name, source, inventory):
    if source.startswith("r11:"):
        if name in {"uart_tx", "arbiter"}:
            return "../external/manifest.json"
        folders = {"casts": "../r11", "memory": "../../examples",
                   "comb": "../../crates/elaborate/tests/fixtures",
                   "bank": "../../crates/elaborate/tests/fixtures"}
        return f"{folders.get(name, '../r0')}/{name}.sv"
    if re.match(r"r\d+:", source):
        folder, top = source.split(":")
        file = "README.md" if folder < "r20" or folder == "r25" else top + ".sv"
        return f"../{folder}/{file}"
    line = inventory.index(f'      "id": "{name}",') + 1
    return f"../r12/matrix.json#L{line}"


def render():
    inventory = (BASE / "matrix.json").read_text()
    report = (BASE / "report.md").read_text().splitlines()
    spec = (HERE / SPEC).read_text().splitlines()
    lines = ["# sv2-1.0 compatibility", "",
             "Each fixture links to its source, configuration or inline matrix entry.",
             "Select an outcome for stage evidence. See [proof boundaries](README.md)",
             "and the [matrix](../r12/matrix.json) for the tested combinations.", "",
             "| Fixture | Contract | Native | Slang | Outside this row |",
             "|---|---|---|---|---|"]
    for row in json.loads(inventory)["rows"]:
        name, milestone = row["id"], row["milestone"]
        link = fixture(name, row["fixture"], inventory.splitlines())
        if not (HERE / link.split("#")[0]).is_file():
            raise ValueError(link)
        heading = next((s[5:] for s in spec if s.startswith(f"#### {milestone} ")),
                       "33 Typed RTL IR")
        anchor = heading.lower().replace(" ", "-")
        cells = [f"[{name}]({link})", f"[{milestone}]({SPEC}#{anchor})"]
        for frontend in ("native", "slang"):
            number, text = next((i, s) for i, s in enumerate(report, 1)
                                if s.startswith(f"| {name} | {frontend} |"))
            outcome = text.split("|")[3].strip()
            cells.append(f"[{outcome}](../r12/report.md#L{number})")
        cells.append(row["excludes"])
        lines.append("| " + " | ".join(cells) + " |")
    return "\n".join(lines) + "\n"


if __name__ == "__main__":
    print(render(), end="")

"""Check the reviewed reference and rank first blockers by independent project reach."""
from collections import Counter, defaultdict
import json
from pathlib import Path
import re
import sys

from run import HERE, STAGES, FRONTS, inventory, upstream_oracle
from sim import testbench


def blocker(name, row):
    message = row["diagnostic"]
    if row["stages"]["profile"] == "rejected":
        return "parallel_case attribute" if name == "picorv32" else "translate_off region"
    for pattern, label in [
        ("directive or macro", "Preprocessor directives"),
        ('found "package"', "Package declarations"),
        ('found ":"', "Named procedural blocks"),
        ("after aig.build", "AIG verification timeout"),
        ("SAT unknown", "Bitblast proof budget"),
        ("dynamic packed write", "Dynamic concatenated write"),
        ("E_UNSUPPORTED: index", "Dynamic concatenated write"),
        ("continuous array write", "Child output driving array element"),
        ("for loop form", "Reset loop using module integer"),
        ("non-ANSI ports", "Non-ANSI ports"),
        ("divisor may be zero", "Unconstrained divisor"),
        ('found "inside"', "Set membership"),
        ('found "<<"', "Streaming concatenation"),
        ('found "typedef"', "Typedef declarations"),
        ("expected literal base", "Sized cast"),
        ("operator or attribute", "Port attribute"),
    ]:
        if pattern in message:
            return label
    raise ValueError(message)


def check(case, data, front):
    row = data["results"][front]
    stages = row["stages"]
    states = list(stages.values())
    if list(stages) != list(STAGES) or data["lint"] != "pass":
        raise ValueError(case["id"])
    if all(v == "pass" for v in states):
        sim = row["simulation"]
        if (sim != (upstream_oracle(case) or data["source"]) or sim["vectors"] != testbench(case)[1]
                or not all(re.fullmatch("[a-f0-9]{64}", h)
                           for h in (sim["sha256"], row["mapped_sha256"]))):
            raise ValueError("invalid evidence "+case["id"])
        return None
    if set(row) != {"diagnostic", "stages"}:
        raise ValueError(row)
    if stages["proof"] in ("timeout", "unknown"):
        if states != ["pass"]*5 + ["blocked"]*2 + [stages["proof"]]:
            raise ValueError(states)
    else:
        i = states.index("rejected")
        if states != ["pass"]*i + ["rejected"] + ["blocked"]*(len(STAGES)-i-1):
            raise ValueError(states)
    return blocker(case["id"], row)


def render(results):
    cases = inventory()
    if set(results) != {c["id"] for c in cases}:
        raise ValueError("incomplete matrix")
    groups = defaultdict(list)
    projects = defaultdict(Counter)
    totals = Counter()
    table = []
    for c in cases:
        name, project = c["id"], c["project"]
        data = results[name]
        if set(data["results"]) != set(FRONTS):
            raise ValueError(name)
        projects[project]["cases"] += 1
        cells = []
        for front in FRONTS:
            label = check(c, data, front)
            row = data["results"][front]
            if label:
                groups[front, label].append((project, name))
            else:
                projects[project][front] += 1
            cells.append(" ".join({"pass": "P", "blocked": "–", "unknown": "U",
                                   "timeout": "T", "rejected": "R"}[v]
                                  for v in row["stages"].values()))
            totals[front, label is None] += 1
        vectors = data["source"]["vectors"] if data["source"] else "–"
        table.append(f"| {project} | `{name}` | {', '.join(c['features'])} | "
                     f"`{cells[0]}` | `{cells[1]}` | {vectors} |")
    print("# R75 external RTL matrix\n")
    print("| Project | Cases | Native passes | Slang passes |\n|---|---:|---:|---:|")
    for project, p in projects.items():
        print(f"| {project} | {p['cases']} | {p['native']} | {p['slang']} |")
    print(f"| **Total** | {len(cases)} | {totals['native', True]} | {totals['slang', True]} |")
    print("\n## First blockers\n")
    print("Ranked by distinct projects, then configurations. Multiple tops can share one source.\n")
    print("| Frontend | Blocker | Projects | Cases | Affected configurations |\n|---|---|---|---:|---|")
    def rank(item):
        key, affected = item
        return -len({p for p, _ in affected}), -len(affected), key
    for (front, label), rows in sorted(groups.items(), key=rank):
        affected = ", ".join(sorted({p for p, _ in rows}))
        names = ", ".join(f"`{n}`" for _, n in rows)
        print(f"| {front} | {label} | {affected} | {len(rows)} | {names} |")
    print("\n## Stages\n")
    print("Each cell lists " + ", ".join(STAGES) + " in order. "
          "P means passed, R expected rejection, U SAT unknown, T wall timeout and – blocked. "
          "A proof can stop the build before mapping. Vectors count observed source samples. "
          "See [reference.json](reference.json) for diagnostics and hashes.\n")
    print("| Project | Configuration | Features | Native | Slang | Vectors |\n|---|---|---|---|---|---:|")
    print("\n".join(table))


if __name__ == "__main__":
    render(json.loads((Path(sys.argv[1]) if len(sys.argv)>1 else HERE/"reference.json").read_text()))

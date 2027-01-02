"""Check the feature register and look up one feature or execution step."""
import argparse
import json
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]


def unique(pairs):
    obj = {}
    for key, value in pairs:
        if key in obj:
            raise ValueError(f"duplicate key {key}")
        obj[key] = value
    return obj


def validate(doc):
    features = doc["features"]
    matrix = json.loads((ROOT / "synth-rs/benchmarks/r12/matrix.json").read_text())
    rows = {"matrix:" + row["id"] for row in matrix["rows"]}

    def evidence(key, refs):
        if not isinstance(refs, list) or not refs:
            raise ValueError(f"{key} needs evidence")
        for ref in refs:
            if ref not in rows and not (ROOT / ref).is_file():
                raise ValueError(f"{key} missing evidence {ref}")

    for key, item in features.items():
        support = item["support"]
        if set(support) not in ({"shared"}, {"native", "slang"}) or any(
                s not in doc["support"] for s in support.values()):
            raise ValueError(f"{key} invalid support")
        if not all(item[field].strip() for field in ("name", "scope", "gap")):
            raise ValueError(f"{key} incomplete scope")
        evidence(key, item["evidence"])

    seen, covered = set(features), set()
    current = None
    for step in doc["milestones"]:
        key, status = step["id"], step["status"]
        if key in seen or status not in doc["workflow"]:
            raise ValueError(f"{key} invalid ID or status")
        seen.add(key)
        if not step["targets"] or not set(step["targets"]) <= features.keys():
            raise ValueError(f"{key} missing or unknown feature")
        covered.update(step["targets"])
        if not step["acceptance"] or not step["action"].strip():
            raise ValueError(f"{key} missing plan")
        if step["evidence"] or status in ("done", "deferred"):
            evidence(key, step["evidence"])
        if status == "deferred" and not step.get("revisit", "").strip():
            raise ValueError(f"{key} missing revisit condition")
        if status == "active" and current:
            raise ValueError(f"finish or defer {current['id']} before starting {key}")
        if status in ("planned", "active") and current is None:
            current = step
    if covered != features.keys():
        raise ValueError(f"untracked features {sorted(features.keys() - covered)}")
    steps = {s["id"]: s for s in doc["milestones"]}
    study, kernel = steps["R72"], steps["R73"]
    if study["status"] in ("done", "deferred"):
        if study["decision"] not in ("go", "defer"):
            raise ValueError("record the R72 decision")
        if study["status"] == "deferred" and study["decision"] != "defer":
            raise ValueError("deferred R72 cannot authorize GPU work")
        if study["decision"] == "defer" and kernel["status"] != "deferred":
            raise ValueError("defer R73 and record its revisit condition")
    if kernel["status"] in ("active", "done") and (
            study["status"] != "done" or study["decision"] != "go"):
        raise ValueError("R73 requires a positive R72 decision")
    return current


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("item", nargs="?", default="next", help="next, check, list, R66 or SV01")
    args = parser.parse_args()
    doc = json.loads((HERE / "FEATURES.json").read_text(), object_pairs_hook=unique)
    current = validate(doc)
    steps = doc["milestones"]
    features = doc["features"]
    if args.item == "check":
        print(f"Validated {len(features)} features and {len(steps)} milestones")
    elif args.item == "list":
        for step in steps:
            print(step["id"], step["status"], step["name"])
    elif args.item.upper() in features:
        key = args.item.upper()
        links = {s["id"]: s["status"] for s in steps if key in s["targets"]}
        print(json.dumps(dict(id=key, **features[key], milestones=links), indent=2))
    else:
        if args.item == "next":
            result = current
        else:
            result = next((s for s in steps if s["id"] == args.item.upper()), None)
            if result is None:
                parser.error(f"unknown item {args.item}")
        print(json.dumps(result, indent=2) if result else "No pending milestones")


if __name__ == "__main__":
    main()

"""Validate and summarize --profile traces for the fixed M10 flow."""

import re
from statistics import median

COUNTERS = ("decisions", "conflicts", "implications", "watch_visits", "watch_moves",
            "learned_clauses", "learned_literals", "nonchronological_jumps")
LIMITS = (1_000_000, 100_000, 4_000_000)


WIDTHS = ("binary", "ternary", "longer")
OUTCOMES = ("satisfied", "moved", "implied", "conflict")
PREPARE = ("cones", "views", "boundary", "miter", "cnf", "probe_setup")
REPLAY = ("bit_replay", "cone_replay", "refine")


def parse(log, flow):
    verbs = [cmd.split()[0] for cmd in flow.split(";") if cmd.strip()]
    passes = []
    for line in log.splitlines():
        if not line.startswith("M10_"):
            continue
        kind, *fields = line.split()
        if kind == "M10_PASS":
            index, verb, ns, status = fields
            i = len(passes)
            if (index != str(i + 1) or i >= len(verbs) or verb != verbs[i]
                    or status != "ok" or not ns.isdecimal()):
                raise ValueError(f"unexpected command record {line}")
            passes.append(dict(command=verb, ns=int(ns), queries=[]))
        elif kind == "M10_SAT" and passes:
            queries = passes[-1]["queries"]
            index, ordinal, outcome, *numbers = fields
            if (index != str(len(passes)) or ordinal != str(len(queries) + 1)
                    or outcome not in ("SAT", "UNSAT") or len(numbers) != 14
                    or not all(n.isdecimal() for n in numbers)):
                raise ValueError(f"unexpected search record {line}")
            ns, variables, clauses, *work = map(int, numbers)
            if tuple(work[-3:]) != LIMITS:
                raise ValueError("changed SAT limits")
            queries.append(dict(ns=ns, outcome=outcome, variables=variables, clauses=clauses,
                                **dict(zip(COUNTERS, work[:-3], strict=True))))
        elif kind == "M10_PROP" and passes and passes[-1]["queries"]:
            queries = passes[-1]["queries"]
            q = queries[-1]
            index, ordinal, *numbers = fields
            if (index != str(len(passes)) or ordinal != str(len(queries))
                    or "propagation" in q or len(numbers) != 14
                    or not all(n.isdecimal() for n in numbers)):
                raise ValueError(f"unexpected propagation record {line}")
            ns, calls, *counts = map(int, numbers)
            if (ns > q["ns"] or sum(counts) != q["watch_visits"]
                    or counts[1] or sum(counts[1::4]) != q["watch_moves"]
                    or sum(counts[2::4]) > q["implications"]
                    or sum(counts[3::4]) > q["conflicts"]
                    or (not calls and (ns or any(counts)))):
                raise ValueError("inconsistent propagation measurements")
            q.update(prop_ns=ns, prop_calls=calls, propagation=counts)
        elif kind == "M10_SWEEP" and passes:
            index, phase, calls, ns = fields
            phases = passes[-1].setdefault("phases", {})
            if (index != str(len(passes)) or passes[-1]["command"] != "sweep"
                    or phase not in PREPARE + REPLAY or phase in phases
                    or not calls.isdecimal() or not ns.isdecimal() or int(calls) == 0):
                raise ValueError(f"unexpected sweep record {line}")
            phases[phase] = dict(calls=int(calls), ns=int(ns))
        else:
            raise ValueError(f"unexpected record {line}")
    if len(passes) != len(verbs):
        raise ValueError("missing command records")
    for p in passes:
        if any("propagation" not in q for q in p["queries"]):
            raise ValueError("missing propagation measurements")
        phases = sum(t["ns"] for t in p.get("phases", {}).values())
        if phases + sum(q["ns"] for q in p["queries"]) > p["ns"]:
            raise ValueError("measured time exceeds command time")
    return passes


def validate(log, passes, stages):
    """Match each command's trailing proofs and any preceding local searches."""
    reported = re.findall(r"^  search: decisions (\d+)/\d+ conflicts (\d+)/", log, re.M)
    proofs = []
    for p in passes:
        cmd = p["command"]
        queries = p["queries"]
        count = 2 if cmd == "techmap" else int(cmd in stages or (cmd == "synth" and "memory" in stages))
        if len(queries) < count:
            raise ValueError(f"missing {cmd} proof")
        local = queries[:len(queries) - count]
        proofs.extend(queries[len(local):])
        if cmd in ("rewrite", "sweep"):
            pattern = (r"replacements (\d+)" if cmd == "rewrite"
                       else r"candidates (\d+) merges (\d+) rejected (\d+)")
            match = re.search(rf"^{cmd}: .* {pattern} local decisions (\d+) ", log, re.M)
            if not match:
                raise ValueError(f"missing {cmd} local counts")
            unsat = sum(q["outcome"] == "UNSAT" for q in local)
            counts = [unsat] if cmd == "rewrite" else [len(local), unsat, len(local) - unsat]
            counts.append(sum(q["decisions"] for q in local))
            if counts != list(map(int, match.groups())) or (cmd == "rewrite" and unsat != len(local)):
                raise ValueError(f"{cmd} local search mismatch")
            if cmd == "sweep":
                expected = {k: len(local) for k in PREPARE if local}
                expected.update({k: len(local) - unsat for k in REPLAY if len(local) > unsat})
                if {k: t["calls"] for k, t in p.get("phases", {}).items()} != expected:
                    raise ValueError("sweep phase count mismatch")
        elif local:
            raise ValueError(f"extra {cmd} queries")
        p["local_count"] = len(local)
    if (len(proofs) != len(stages) or any(q["outcome"] != "UNSAT" for q in proofs)
            or [(str(q["decisions"]), str(q["conflicts"])) for q in proofs] != reported):
        raise ValueError("stage search mismatch")


def summarize(trials):
    result = []
    for group in zip(*trials, strict=True):
        first = group[0]
        queries = first["queries"]
        ignore_times = {"ns": 0, "prop_ns": 0}
        for searches in zip(*(p["queries"] for p in group), strict=True):
            if any((q | ignore_times) != (searches[0] | ignore_times) for q in searches[1:]):
                raise ValueError("search workload changed between trials")
        row = dict(command=first["command"], median_ns=median(p["ns"] for p in group))
        if queries:
            local = first["local_count"]
            row["propagation"] = dict(
                median_ns=median(sum(q["prop_ns"] for q in p["queries"]) for p in group),
                calls=sum(q["prop_calls"] for q in queries))
            for i, width in enumerate(WIDTHS):
                row["propagation"][width] = {
                    key: sum(q["propagation"][4*i + j] for q in queries)
                    for j, key in enumerate(OUTCOMES)
                }
            row.update(queries=len(queries), sat=sum(q["outcome"] == "SAT" for q in queries),
                       local_queries=local,
                       solver_median_ns=median(sum(q["ns"] for q in p["queries"]) for p in group),
                       local_median_ns=median(sum(q["ns"] for q in p["queries"][:local]) for p in group),
                       max_variables=max(q["variables"] for q in queries),
                       max_clauses=max(q["clauses"] for q in queries),
                       **{k: sum(q[k] for q in queries) for k in COUNTERS})
        if "phases" in first:
            row["phases"] = {
                k: dict(calls=t["calls"], median_ns=median(p["phases"][k]["ns"] for p in group))
                for k, t in first["phases"].items()
            }
        result.append(row)
    return result

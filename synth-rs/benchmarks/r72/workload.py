"""Reconstruct ready two-leaf truth operations from pinned structural AIG exports."""
from collections import Counter
from hashlib import sha256
from itertools import product
import re


def project(truth, flag):
    # Input flag 0 preserves both positions. 1 and 2 select a unit leaf.
    pos = flag & 3
    if pos not in (0, 1, 2) or (pos and truth != 2):
        raise ValueError("invalid projection")
    return (truth, 10, 12)[pos] ^ (15 if flag & 4 else 0)


def workload(source, sample):
    if sha256(source).hexdigest() != sample["hashes"]["core_aig.sv"]:
        raise ValueError("AIG export mismatch")
    gates = re.findall(r"^  assign _a(\d+) = (.*?) & (.*?);$", source.decode(), re.M)
    first = int(gates[0][0])
    if first + len(gates) != sample["nodes"]:
        raise ValueError("incomplete AIG")
    cuts, depth = {}, {}
    jobs = bytearray()
    by_level = Counter()
    for i, (node, a, b) in enumerate(gates, first):
        if i != int(node):
            raise ValueError("non-contiguous AND numbering")
        x, y = (pin.removeprefix("~").strip() for pin in (a, b))
        for pin in (x, y):
            if pin.startswith("_a") and int(pin[2:]) >= first and pin not in cuts:
                raise ValueError("non-topological AIG")
            cuts.setdefault(pin, {(pin,): 2})
        name = "_a" + node
        depth[name] = 1 + max(depth.get(x, 0), depth.get(y, 0))
        local = {(name,): 2}
        for (left, lt), (right, rt) in product(cuts[x].items(), cuts[y].items()):
            # With k=2, distinct non-unit separators cannot subsume one another.
            # Lexical leaf order consistently relabels assignment positions.
            union = tuple(sorted(set(left + right)))
            if len(union) != 2 or union in local:
                continue

            def flags(pin, leaves):
                pos = 0 if len(leaves) == 2 else 1 + union.index(leaves[0])
                return pos | (4 if pin.startswith("~") else 0)

            lf, rf = flags(a, left), flags(b, right)
            local[union] = project(lt, lf) & project(rt, rf)
            jobs.extend((lt, rt, lf, rf))
            by_level[depth[name]] += 1
        cuts[name] = local
    return jobs, dict(ands=len(gates), levels=max(depth.values()), widest_and_level=max(
        Counter(depth.values()).values()), widest_cut_level=max(by_level.values()),
        merges=len(jobs)//4, job_hash=sha256(jobs).hexdigest())


def exhaustive():
    operands = [(t, f) for t in range(16) for f in range(8)
                if f & 3 == 0 or (t == 2 and f & 3 in (1, 2))]
    return bytes(v for (a, f), (b, g) in product(operands, repeat=2) for v in (a, b, f, g))

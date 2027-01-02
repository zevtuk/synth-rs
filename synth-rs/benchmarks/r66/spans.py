"""Decode the structured fork/join tree emitted by --trace. Times are ns."""
from collections import Counter, defaultdict
from dataclasses import dataclass


@dataclass(frozen=True)
class Span:
    id: int
    parent: int
    worker: str
    start: int
    end: int
    name: str
    size: int
    partitions: int = 0
    hits: int = 0
    queries: int = 0
    decisions: int = 0
    conflicts: int = 0
    sat_ns: int = 0

    @property
    def duration(self):
        return self.end - self.start


def parse(text):
    spans = []
    for line in text.splitlines():
        version, key, parent, worker, start, end, name, *counts = line.split()
        if version != "R66_V1" or len(counts) != 7:
            raise ValueError(line)
        spans.append(Span(int(key), int(parent), worker, int(start), int(end), name, *map(int, counts)))
    return sorted(spans, key=lambda s: s.id)


def analyze(spans, wall_ns):
    children = defaultdict(list)
    ids = set()
    totals = Counter()
    for s in spans:
        if (s.id in ids or s.parent >= s.id or s.parent < 0 or s.start < 0 or s.duration < 0
                or min(s.size, s.partitions, s.hits, s.queries, s.decisions, s.conflicts, s.sat_ns) < 0
                or s.hits > s.partitions or s.sat_ns > s.duration):
            raise ValueError(f"invalid span {s}")
        ids.add(s.id)
        children[s.parent].append(s)
        for field in ("queries", "partitions", "hits", "decisions", "conflicts", "sat_ns"):
            totals[field] += getattr(s, field)
    if children.keys() - ids != {0} or len(children[0]) != 1:
        raise ValueError("orphan or duplicate trace root")
    root = children[0][0]
    if root.name != "script" or root.end > wall_ns:
        raise ValueError("trace outside measured CLI lifetime")

    # A node describes an exclusive interval. In a batch each candidate
    # depends on the fork. The continuation depends on every worker exit.
    tasks = []
    batches = []
    commands = []
    work = Counter()

    def task(name, ns, owner, deps):
        if ns < 0:
            raise ValueError(f"overlapping serial siblings in {owner}")
        tasks.append(dict(name=name, ns=ns, span=owner.id, after=deps))
        return [len(tasks)-1]

    def visit(parent, deps):
        group = sorted(children[parent.id], key=lambda s: (s.start, s.id))
        for child in group:
            if not parent.start <= child.start <= child.end <= parent.end:
                raise ValueError(f"span outside parent {child}")
        workers = [s for s in group if s.worker != parent.worker]
        if parent.name == "batch" and parent.size > 1 and not workers:
            raise ValueError("missing candidate workers")
        if workers:
            joins = [s for s in group if s.worker == parent.worker]
            if (parent.name != "batch" or len(workers) != parent.size or len(joins) != len(workers)
                    or len({s.worker for s in workers}) != parent.size
                    or any(s.name != "worker" for s in workers)
                    or any(s.name != "join" for s in joins)
                    or any(s.end > joins[-1].end for s in workers)
                    or any(a.end > b.start for a, b in zip(joins, joins[1:]))):
                raise ValueError("unexpected parallel topology")
            exits = []
            for worker in workers:
                launch = task("dispatch", worker.start-parent.start, worker, deps)
                exits.extend(visit(worker, launch))
            last = max(s.end for s in workers)
            batches.append(dict(span=parent.id, elapsed_ns=parent.duration,
                                workers=[s.id for s in workers],
                                work_ns=[s.duration for s in workers],
                                join_ns=sum(s.duration for s in joins),
                                start_offsets_ns=[s.start-parent.start for s in workers],
                                finish_gap_ns=[last-s.end for s in workers]))
            return task("resume", parent.end-last, parent, exits)
        cursor = parent.start
        for child in group:
            if parent == root:
                commands.append(dict(index=child.size, name=child.name, ns=child.duration))
            if child.start != cursor:
                deps = task(parent.name, child.start-cursor, parent, deps)
            deps = visit(child, deps)
            cursor = child.end
        own = parent.duration - sum(s.duration for s in group)
        if parent.sat_ns > own:
            raise ValueError("SAT work exceeds exclusive time")
        work[parent.name] += own
        return task(parent.name, parent.end-cursor, parent, deps)

    tail, = visit(root, [])
    distance, pred = [], []
    for t in tasks:
        prev = max(t["after"], key=distance.__getitem__, default=None)
        pred.append(prev)
        distance.append(t["ns"] + (distance[prev] if prev is not None else 0))
    if distance[tail] != root.duration:
        raise ValueError("critical chain failed wall-time reconciliation")
    chain = []
    exclusive = Counter()
    while tail is not None:
        chain.append(tail)
        t = tasks[tail]
        exclusive[t["name"]] += t["ns"]
        tail = pred[tail]
    totals["uncached"] = totals["partitions"] - totals["hits"]
    return dict(trace_ns=root.duration, outside_ns=wall_ns-root.duration, counters=totals,
                commands=commands, batches=batches, work_ns=work, critical_ns=exclusive,
                tasks=tasks, critical_chain=chain[::-1])

# P10 parity proof coverage

The [P10 run](parity-reference.json) repeats [P9](REAL.md) with the
same 54 flow inputs, library, verification gates and SAT limits. Native
combinational coverage rose from 15/16 to **16/16**. All 16 met 1 ns
versus 15 for Yosys/ABC. The other 53 rows retained their status and,
where available, mapped netlist hash, area and OpenSTA delay. The three
sequential coverage gaps remain.

The [P8 arithmetic suite](PHASE.md) also passed all 40 runs. Repeating
`qor.py` with `--carry` reproduced every RTL hash, mapped netlist hash,
area and OpenSTA delay in [the P8 archive](phase-reference.json).

The newly verified 64-bit PULP Gray decoder passed 195 Icarus vectors,
native equivalence and independent ABC equivalence. OpenSTA measured
0.538332 ns versus 0.546148 ns for Yosys/ABC. Its area was 533.596 versus
442.092, a 20.7% penalty. This change lets a proof finish. It does not
optimize the mapped structure or establish a general speed advantage.

## Diagnosis and controls

Each decoded bit reduces an overlapping input slice with XOR. The
structural matcher tries to disprove a possible match by assigning two
gate outputs different values, then branching on their inputs. The SAT
solver already knew how to retain a binary implication when propagation
under the first decision contradicted the second choice. The eligibility
test required exactly two mandatory choices. Appending gate inputs made
these structural probes ineligible.

I isolated the two effects of changing the required prefix on the same
64-bit bitblast query. All variants retained the original CNF and limits.

| Branching on gate inputs | Cache proved parity implications | Decisions | Conflicts | Learned literals | Result |
|---|---|---:|---:|---:|---|
| Required (P9) | No | 83,249 | 70,060 | 3,999,955 | Limit |
| Optional | No | 83,249 | 70,060 | 3,999,955 | Limit |
| Optional | Yes | 32,188 | 19,965 | 63,508 | UNSAT |
| Required (P10) | Yes | 32,188 | 19,965 | 63,508 | UNSAT |

P10 keeps the original branch policy. Only structural XOR/XNOR pairs
gain cache eligibility. A signature match alone proves nothing. With
one decision `a`, if propagation forces the opposite of the second
choice `b`, the existing solver may retain `!a OR !b`. It checks the
decision, variable identities, forced value and level before charging
two literals to the same budget. The full disagreement query still
requires UNSAT. A SAT witness still requires replay.

The cost varies by width. The following counts use the P9 wrappers and
the standalone bitblast command below. The 64-bit P9 counts stop at
budget exhaustion, so they cannot measure a completed-proof speedup.

| Width | P9 learned literals | P10 learned literals | P9 watch visits | P10 watch visits |
|---|---:|---:|---:|---:|
| 8 | 701 | 854 | 24,002 | 25,037 |
| 32 | 23,828 | 15,227 | 4,604,381 | 782,679 |
| 64 | 3,999,955 | 63,508 | 749,808,376 | 5,856,887 |

## Reproduction

Build the CLI at P9 commit `e4deea2` and at P10 in separate worktrees.
Run the [P9 procedure](REAL.md#reproduction-and-interpretation) in a fresh
output directory per revision. From each `cc_gray_to_binary-W-auto`
directory, substitute the corresponding absolute path to the CLI.

```sh
/path/to/synth-rs -p 'read_verilog rtl.sv; synth -top dut; bitblast; stat'
```

For the optional-branch controls, in the structural probe builder set
`probe.required` to 2 for parity pairs after appending the inputs. To
disable caching in that control, exclude those marked pairs from the
level-one implication check. Leave simulation probes and budgets unchanged.
The 64-bit query has 65 sources, 2,593 observables, 11,685 variables and
38,951 clauses. The production regression also checks a smaller injected
phase fault, budget exhaustion and an independent 64-bit suffix XOR fixture.

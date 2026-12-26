# M9.7–8 · Production gap register

**Release decision — blocked for fabrication.** The [two M9 handoffs](../M9.md)
supply educational functional evidence. The following activities have no
production evidence in these packages. The roles and exit evidence below
are a suggested review plan. Actual deliverables depend on the chosen
process, IP, product and foundry. A design-specific exception needs a
documented rationale and reviewer.

## M9.7 · Logic, test, power and clock domains

| Open area | Why it matters | Suggested owner and evidence needed |
|---|---|---|
| Requirements and functional verification | LEC can preserve a bug in the reference. Two-state models cannot establish X behavior | Design and verification teams approve the specification, initialization assumptions, assertions, coverage and outstanding waivers |
| Production LEC | The [two external checks](../M9.md#independent-equivalence) cover only their exact bytes and models. Scan, power cells and engineering changes alter correspondence | Formal team reruns reference-to-implementation checks for each changed boundary with production cell models, state maps, test-mode assumptions and all unproven points reviewed |
| DFT and scan | No chain insertion, test clocks, controllability checks, ATPG or coverage measurement. The memory example expands to FFs | Test team provides scan architecture, test-rule reports, chain validation, ATPG fault coverage and any required memory BIST, plus functional-mode equivalence |
| UPF/CPF and multiple supplies | Implicit power pins and Boolean behavior do not express isolation, retention, level shifting, power sequencing or powered-off states | Low-power team reviews power intent, domain crossings, supplies, inserted cells and power-aware verification per operating mode |
| CDC and RDC | Legal edge syntax and a single-clock setup calculation cannot establish synchronization, metastability safety or reset release | Clock/reset owners inventory domains, check synchronizers, handshakes, reconvergence and reset deassertion, and review violations and waivers. Record applicability even for a single domain |
| IP and macros | No qualified RAM, analog, pad or hard-IP views were included | Integration team supplies matching functional, timing and physical views, black-box contracts and integration checks |

## M9.8 · Implementation and signoff

| Open area | Missing evidence or assumption | Suggested owner and evidence needed |
|---|---|---|
| Process and library selection | Synthetic area and timing, no PDK, process corner or foundry-qualified views | Technology owner freezes PDK and library releases, operating limits, Liberty corners, LEF and layout views, extraction and verification decks |
| Physical design | No floorplan, pad plan, power grid, placement, physical synthesis, clock-tree synthesis, routing or fill | Implementation team supplies routed database, clock and congestion reports, connectivity checks, layout stream and final netlist matched to the release |
| Parasitic extraction | M8 assumes zero wire capacitance and delay | Extraction owner supplies corner-specific parasitics with net and pin name coverage, coupling assumptions and annotation checks |
| Signoff timing | Setup estimates omit slew, propagated clocks, skew, jitter, variation, hold, recovery and removal. No multi-mode or multi-corner closure | STA owner validates clocks, I/O budgets, exceptions, mode constraints, unconstrained endpoints and disabled arcs. Run qualified setup, hold and other required checks with extracted loads across approved modes and corners |
| Power integrity and reliability | No activity-based power, static or dynamic IR drop, electromigration or thermal evidence | Power team supplies operating scenarios, activity coverage, power-grid analysis and signed IR/EM and thermal review |
| Physical verification and release | No foundry DRC, LVS, ERC, antenna or density evidence and no final stream review | Physical verification and release owners run the approved decks, reconcile layout against the final schematic, close violations or obtain authorized waivers, and freeze checksums and approvals for the delivered stream |

A change to the design, library, constraints, power intent or layout can
invalidate earlier results. Track the exact inputs to each check and rerun
affected checks, including equivalence after logic changes. No item above
is closed by the positive educational slack or by the two logic proofs.

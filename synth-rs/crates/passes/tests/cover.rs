use ir::{Aig, AigBuilder, AigSource, BitId, Literal};
use passes::{
    aig, bitblast,
    equiv::sat::Limits,
    techmap::{cover_aig, cover_aig_with_limits, CombinationalCover},
};
use techlib::{parse_liberty, validate_mapped, TechLibrary};

fn library() -> TechLibrary {
    parse_liberty(
        "edu",
        include_str!("../../../examples/techlib/educational.lib"),
    )
    .unwrap()
}

fn graph(n: u32, build: impl FnOnce(&mut AigBuilder, &[Literal]) -> Vec<Literal>) -> Aig {
    let mut b = AigBuilder::new("test");
    let inputs = (0..n)
        .map(|i| {
            b.add_input(format!("i{i}"), AigSource::Port(BitId(i)))
                .unwrap()
        })
        .collect::<Vec<_>>();
    for (i, l) in build(&mut b, &inputs).into_iter().enumerate() {
        b.add_output(format!("y{i}"), l).unwrap();
    }
    b.finish().unwrap()
}

fn names(c: &CombinationalCover) -> Vec<&str> {
    c.slice
        .module
        .instances
        .iter()
        .map(|i| i.cell.as_str())
        .collect()
}

#[test]
fn share_both_phases_and_charge_real_inverters() {
    let g = graph(2, |b, x| {
        let a = b.and(x[0], x[1]).unwrap();
        vec![a, !a, !a, x[0], !x[0], !x[0]]
    });
    let lib = library();
    let cover = cover_aig(&g, &lib, 4).unwrap();
    assert_eq!(cover, cover_aig(&g, &lib, 4).unwrap());
    assert_eq!(cover.area, 2.);
    assert_eq!(names(&cover), ["INV", "NAND2", "INV"]);
    let roots = &cover.slice.module.ports[1].bits;
    assert_eq!(roots[1], roots[2]);
    assert_eq!(roots[4], roots[5]);
    assert_eq!(roots[3], cover.slice.module.ports[0].bits[0]);
    assert_eq!(cover.proof_stats.observables, 6);
}

#[test]
fn exact_ties_are_shared_and_required_only_when_used() {
    let g = graph(0, |_, _| vec![Literal::ONE, Literal::ZERO, Literal::ONE]);
    let mut lib = library();
    let cover = cover_aig(&g, &lib, 2).unwrap();
    assert_eq!(cover.area, 0.5);
    assert_eq!(cover.slice.module.instances.len(), 2);
    assert_eq!(
        cover.slice.module.ports[0].bits[0],
        cover.slice.module.ports[0].bits[2]
    );
    lib.cells.retain(|c| c.name != "TIE1");
    let e = cover_aig(&g, &lib, 4).unwrap_err();
    assert_eq!(e.code, "E_MAP");
    assert!(e.message.contains("tie"));
    let low = graph(0, |_, _| vec![Literal::ZERO]);
    assert_eq!(names(&cover_aig(&low, &lib, 1).unwrap()), ["TIE0"]);
}

#[test]
fn skip_uncoverable_intermediates_but_fail_on_unreachable_root_phase() {
    let g = graph(3, |b, x| {
        let ab = b.and(x[0], x[1]).unwrap();
        vec![b.and(ab, x[2]).unwrap()]
    });
    let mut lib = library();
    lib.cells.retain(|c| c.name == "AND3");
    assert_eq!(names(&cover_aig(&g, &lib, 3).unwrap()), ["AND3"]);
    assert_eq!(cover_aig(&g, &lib, 2).unwrap_err().code, "E_MAP");
    let inv = graph(1, |_, x| vec![!x[0]]);
    assert_eq!(cover_aig(&inv, &lib, 4).unwrap_err().code, "E_MAP");
    assert_eq!(cover_aig(&inv, &lib, 5).unwrap_err().code, "E_LIMIT");
}

#[test]
fn multi_output_cell_connects_unused_output_too() {
    let g = graph(2, |b, x| {
        let a = b.and(x[0], !x[1]).unwrap();
        let z = b.and(!x[0], x[1]).unwrap();
        vec![!b.and(!a, !z).unwrap()]
    });
    let mut lib = library();
    lib.cells.retain(|c| c.name == "HA");
    let c = cover_aig(&g, &lib, 2).unwrap();
    assert_eq!(names(&c), ["HA"]);
    let pins = &c.slice.module.instances[0].pins;
    assert_eq!(pins["S"], c.slice.module.ports[1].bits[0]);
    assert_ne!(pins["CO"], pins["S"]);
    validate_mapped(&c.slice, &lib).unwrap();
}

// Independent tiny oracle. Enumerate every subset of all useful AND2/AND3
// gates for ab, abc, abd. Each selected gate is charged once, regardless of
// how many roots consume it. No cut or matching APIs are used here.
fn oracle(roots: u8, two: f64, three: f64) -> f64 {
    let mut best = f64::INFINITY;
    for mask in 0u8..32 {
        let ab = mask & 1 != 0;
        let abc = mask & 2 != 0 && ab || mask & 4 != 0;
        let abd = mask & 8 != 0 && ab || mask & 16 != 0;
        let available = u8::from(ab) | (u8::from(abc) << 1) | (u8::from(abd) << 2);
        if roots & !available == 0 {
            best = best.min(
                two * (mask & 11).count_ones() as f64 + three * (mask & 20).count_ones() as f64,
            );
        }
    }
    best
}

#[test]
fn dag_areas_match_exhaustive_subsets_for_all_root_sets() {
    let mut lib = library();
    lib.cells
        .retain(|c| matches!(c.name.as_str(), "AND2" | "AND3"));
    for three in [1.0, 1.5, 1.75, 2.0, 2.5, 3.0] {
        lib.cells
            .iter_mut()
            .find(|c| c.name == "AND3")
            .unwrap()
            .area = three;
        for roots in 1..8 {
            let g = graph(4, |b, x| {
                let ab = b.and(x[0], x[1]).unwrap();
                let abc = b.and(ab, x[2]).unwrap();
                let abd = b.and(ab, x[3]).unwrap();
                [ab, abc, abd]
                    .into_iter()
                    .enumerate()
                    .filter_map(|(i, l)| (roots & (1 << i) != 0).then_some(l))
                    .collect()
            });
            let c = cover_aig(&g, &lib, 3).unwrap();
            assert!(!c.pruned);
            assert_eq!(
                c.area,
                oracle(roots, 1.25, three),
                "roots {roots} AND3 area {three}"
            );
        }
    }
}

fn from_sv(text: &str) -> Aig {
    let ast = sv_frontend::parse_file("fixture.sv", text).unwrap();
    let word = elaborate::elaborate(&ast).unwrap();
    let bits = bitblast(&word).unwrap().0;
    aig(&bits).unwrap().0
}

#[test]
fn actual_designs_prove_all_observables_including_register_sinks() {
    let lib = library();
    for (tag, src) in [
        ("controls", include_str!("../../../examples/controls.sv")),
        ("bench", include_str!("../../../examples/aig_bench.sv")),
    ] {
        let g = from_sv(src);
        let c = cover_aig(&g, &lib, 4).unwrap();
        assert_eq!(c.proof_stats.observables, g.roots().count());
        // The miter restores the clock-only input in controls.
        assert_eq!(
            c.proof_stats.sources,
            g.inputs.len() + usize::from(tag == "controls")
        );
        assert_eq!(validate_mapped(&c.slice, &lib).unwrap().area, c.area);
        assert!(c
            .slice
            .module
            .instances
            .iter()
            .all(|i| lib.cell(&i.cell).unwrap().ff.is_none()));
        println!(
            "{tag} ANDs={} cells={} area={} pruned={} UNSAT observables={}",
            g.and_nodes.len(),
            names(&c).len(),
            c.area,
            c.pruned,
            c.proof_stats.observables
        );
        if tag == "bench" {
            assert!(c.pruned);
            let limits = Limits {
                max_decisions: 0,
                ..Limits::default()
            };
            let e = cover_aig_with_limits(&g, &lib, 4, limits).unwrap_err();
            assert_eq!(e.code, "E_LIMIT");
            assert!(e.message.contains("max_decisions"), "{e}");
        }
    }
}

#[test]
fn coalesce_identical_half_adder_inputs_across_different_roots() {
    let g = graph(2, |b, x| {
        let carry = b.and(x[0], x[1]).unwrap();
        let a = b.and(x[0], !x[1]).unwrap();
        let z = b.and(!x[0], x[1]).unwrap();
        vec![carry, !b.and(!a, !z).unwrap()]
    });
    let mut lib = library();
    lib.cells.retain(|c| c.name == "HA");
    let c = cover_aig(&g, &lib, 2).unwrap();
    assert_eq!(names(&c), ["HA"]);
    assert_eq!(c.area, 2.75);
    let pins = &c.slice.module.instances[0].pins;
    assert_eq!(c.slice.module.ports[1].bits, [pins["CO"], pins["S"]]);
}

#[test]
fn choose_direct_negative_phase_or_pay_for_an_inverter() {
    let mut lib = library();
    lib.cells
        .retain(|c| matches!(c.name.as_str(), "NAND2" | "INV"));
    for invert in [true, false] {
        let g = graph(2, |b, x| {
            let y = b.and(x[0], x[1]).unwrap();
            vec![if invert { !y } else { y }]
        });
        let c = cover_aig(&g, &lib, 2).unwrap();
        assert_eq!(c.area, if invert { 1. } else { 1.5 });
        assert_eq!(c.slice.module.instances.len(), if invert { 1 } else { 2 });
    }
    lib.cells.retain(|c| c.name == "NAND2");
    let g = graph(2, |b, x| vec![b.and(x[0], x[1]).unwrap()]);
    assert_eq!(cover_aig(&g, &lib, 2).unwrap_err().code, "E_MAP");
}

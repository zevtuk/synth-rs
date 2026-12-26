use ir::{AigBuilder, AigSource, BitId, NodeId};
use passes::{
    aig::{enumerate_cuts, Cut},
    techmap::{CellMatch, CutMatcher},
};
use std::collections::BTreeSet;
use techlib::{parse_liberty, TechLibrary};

fn library() -> TechLibrary {
    parse_liberty(
        "edu",
        include_str!("../../../examples/techlib/educational.lib"),
    )
    .unwrap()
}

// Evaluate from the named connections, independently of the index's row projection.
fn replay(cut: &Cut, m: &CellMatch) {
    assert!(m.cell.ff.is_none());
    let table = m
        .cell
        .output_pins
        .iter()
        .find(|p| p.name == m.output)
        .unwrap()
        .function
        .as_ref()
        .unwrap();
    let mut leaves = m.inputs.iter().map(|(_, l)| l.node).collect::<Vec<_>>();
    leaves.sort();
    assert_eq!(leaves, cut.leaves);
    for row in 0..1usize << leaves.len() {
        let mut address = 0;
        for pin in m.cell.input_pins.iter().rev() {
            let lit = m.inputs.iter().find(|(p, _)| p == pin).unwrap().1;
            let value =
                (row & (1 << leaves.iter().position(|&id| id == lit.node).unwrap()) != 0) ^ lit.neg;
            address = 2 * address + usize::from(value);
        }
        assert_eq!(
            (table.as_bytes()[address] == b'1') ^ m.output_inverted,
            cut.truth & (1 << row) != 0
        );
    }
}

#[test]
fn every_phase_and_permutation_is_present_exactly_once() {
    let mut lib = library();
    let extra = parse_liberty(
        "four",
        r#"library(L){cell(F){area:1;
        pin(A){direction:input;} pin(B){direction:input;}
        pin(C){direction:input;} pin(D){direction:input;}
        pin(Y){direction:output;function:"A & (B | (C ^ D))";}
    }}"#,
    )
    .unwrap();
    lib.cells.extend(extra.cells);
    let matcher = CutMatcher::new(&lib).unwrap();
    let mut seen = BTreeSet::new();
    for n in 0..=4 {
        let mut cut = Cut {
            leaves: (1..=n).map(|i| NodeId(i * 7)).collect(),
            truth: 0,
        };
        for truth in 0..(1u32 << (1 << n)) {
            cut.truth = truth as u16;
            for m in matcher.match_cut(&cut).unwrap() {
                replay(&cut, &m);
                assert!(seen.insert((&m.cell.name, m.output, m.inputs, m.output_inverted)));
            }
        }
    }
    // Per output of arity n there are n! permutations times 2^(n+1) phases.
    assert_eq!(seen.len(), 2 * 2 + 2 * 4 + 8 * 16 + 4 * 96 + 768);
}

#[test]
fn match_a_real_mux_cone_with_permuted_and_complemented_pins() {
    let mut b = AigBuilder::new("example");
    let s = b.add_input("s", AigSource::Port(BitId(1))).unwrap();
    let x = b.add_input("x", AigSource::Port(BitId(2))).unwrap();
    let y = b.add_input("y", AigSource::Port(BitId(3))).unwrap();
    let lhs = b.and(!s, !x).unwrap();
    let rhs = b.and(s, y).unwrap();
    let root = b.and(!lhs, !rhs).unwrap();
    b.add_output("z", root).unwrap();
    let g = b.finish().unwrap();
    let cuts = enumerate_cuts(&g, 3).unwrap();
    let cut = cuts
        .last()
        .unwrap()
        .iter()
        .find(|c| c.leaves.len() == 3)
        .unwrap();
    let lib = library();
    let matcher = CutMatcher::new(&lib).unwrap();
    let matches = matcher.match_cut(cut).unwrap();
    assert_eq!(matches, matcher.match_cut(cut).unwrap());
    assert!(matches.iter().any(|m| m.cell.name == "MUX2"
        && m.output_inverted
        && m.inputs == [("A", !x), ("B", y), ("S", s)]));
    for m in &matches {
        replay(cut, m);
    }
}

#[test]
fn distinguish_missing_matches_invalid_cuts_and_invalid_library() {
    let mut lib = library();
    let matcher = CutMatcher::new(&lib).unwrap();
    let cut = Cut {
        leaves: vec![NodeId(1), NodeId(2), NodeId(3)],
        truth: 0x96,
    };
    assert!(matcher.match_cut(&cut).unwrap().is_empty());
    for (ids, truth) in [
        (vec![0], 1),
        (vec![2, 1], 0),
        (vec![2, 2], 1),
        (vec![1, 2, 3, 4, 5], 0),
        (vec![], 2),
        (vec![1], 4),
    ] {
        let bad = Cut {
            leaves: ids.into_iter().map(NodeId).collect(),
            truth,
        };
        assert_eq!(matcher.match_cut(&bad).unwrap_err().code, "E_MAP");
    }
    lib.cells[0].output_pins[0].function = None;
    assert_eq!(CutMatcher::new(&lib).err().unwrap().code, "E_LIB");
}

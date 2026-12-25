use ir::{BitCellKind::*, *};

fn span() -> SourceSpan {
    SourceSpan {
        file: "top.sv".into(),
        start: 8,
        end: 13,
        line: 2,
        column: 1,
    }
}

fn invalid(n: &BitNetlist, code: &str) -> BitError {
    let e = n.validate().unwrap_err();
    assert_eq!(e.layer, "bit");
    assert_eq!(e.code, code, "{e}");
    e
}

fn circuit() -> BitNetlist {
    let mut b = BitBuilder::new("pair");
    let a = b.add_bit("a", None).unwrap();
    let t = b.add_bit("t", None).unwrap();
    let y = b.add_bit_with_origin("y", None, Some(span())).unwrap();
    b.add_port("a", Direction::Input, vec![a]);
    b.add_port("out", Direction::Output, vec![y, t]);
    b.add_cell_with_origin(Xor2 { a: t, b: t, y }, None, Some(span()))
        .unwrap();
    b.add_cell(Not { a, y: t }, None).unwrap();
    b.finish().unwrap()
}

#[test]
fn builder_orders_cells_without_renumbering_or_changing_port_order() {
    let n = circuit();
    assert_eq!(n, circuit());
    assert_eq!(n.kind, "bit_netlist");
    assert_eq!(n.ir_version, "0.1");
    assert_eq!(n.module.ports[1].bits, [BitId(2), BitId(1)]);
    assert_eq!(n.module.bits[2].origin, Some(span()));
    assert_eq!(n.module.cells[1].origin, Some(span()));
    let ids: Vec<_> = n.module.cells.iter().map(|c| c.id).collect();
    assert_eq!(ids, [CellId(1), CellId(0)]);
    assert_eq!(validate_bit(&n).unwrap(), ids);
}

#[test]
fn all_combinational_primitives_report_their_pins() {
    let mut builder = BitBuilder::new("primitives");
    let a = builder.add_bit("a", None).unwrap();
    let b = builder.add_bit("b", None).unwrap();
    let s = builder.add_bit("s", None).unwrap();
    builder.add_port("in", Direction::Input, vec![a, b, s]);
    let mut outputs = vec![];
    for i in 0..11 {
        let y = builder.add_bit(format!("y{i}"), None).unwrap();
        let kind = match i {
            0 => Const0 { y },
            1 => Const1 { y },
            2 => Buf { a, y },
            3 => Not { a, y },
            4 => And2 { a, b, y },
            5 => Or2 { a, b, y },
            6 => Xor2 { a, b, y },
            7 => Nand2 { a, b, y },
            8 => Nor2 { a, b, y },
            9 => Xnor2 { a, b, y },
            _ => Mux2 {
                sel: s,
                t: a,
                f: b,
                y,
            },
        };
        let expected = match i {
            0 | 1 => vec![],
            2 | 3 => vec![a],
            10 => vec![s, a, b],
            _ => vec![a, b],
        };
        assert_eq!(kind.inputs().collect::<Vec<_>>(), expected);
        assert_eq!(kind.output(), y);
        builder.add_cell(kind, None).unwrap();
        outputs.push(y);
    }
    builder.add_port("y", Direction::Output, outputs);
    let n = builder.finish().unwrap();
    assert_eq!(n.validate().unwrap().len(), 11);
}

#[test]
fn sparse_ids_and_noncanonical_independent_order() {
    let mut n = circuit();
    let a = BitId(u32::MAX);
    n.module.bits[0].id = a;
    n.module.ports[0].bits[0] = a;
    n.module.bits.reverse();
    n.module.cells[0].kind = Not { a, y: BitId(1) };
    n.module.cells[0].id = CellId(99);
    n.module.cells[1].kind = Buf { a, y: BitId(2) };
    assert_eq!(n.validate().unwrap(), [CellId(0), CellId(99)]);
    n.module.cells.reverse();
    assert_eq!(n.validate().unwrap(), [CellId(0), CellId(99)]);
}

#[test]
fn unordered_storage_is_distinct_from_a_cycle() {
    let mut n = circuit();
    n.module.cells.reverse();
    assert_eq!(n.topological_order().unwrap(), [CellId(1), CellId(0)]);
    assert_eq!(invalid(&n, "E_BIT").span, Some(span()));
    n.module.cells[1].kind = Not {
        a: BitId(2),
        y: BitId(1),
    };
    invalid(&n, "E_LOOP");
    // Cell 0 is blocked by cell 1's self-loop, but is outside it.
    n.module.cells[1].kind = Not {
        a: BitId(1),
        y: BitId(1),
    };
    assert!(invalid(&n, "E_LOOP").message.contains("cell 1 "));
}

#[test]
fn malformed_headers_ids_ports_and_locations() {
    let mut n = circuit();
    n.kind = WORD_KIND.into();
    invalid(&n, "E_UNSUPPORTED");
    n.kind = BIT_KIND.into();
    n.ir_version = "2.0".into();
    invalid(&n, "E_UNSUPPORTED");
    let mut n = circuit();
    n.module.bits[1].id = BitId(0);
    invalid(&n, "E_ID");
    let mut n = circuit();
    n.module.cells[1].id = CellId(1);
    invalid(&n, "E_ID");
    let mut n = circuit();
    n.module.ports[1].bits.clear();
    invalid(&n, "E_WIDTH");
    n.module.ports[1].bits.push(BitId(42));
    invalid(&n, "E_REF");
    n.module.ports[1].name = "a".into();
    invalid(&n, "E_ID");
    let mut n = circuit();
    n.module.bits[2].origin.as_mut().unwrap().line = 0;
    invalid(&n, "E_SPAN");
    let mut n = circuit();
    n.module.cells[0].span = Some(SourceSpan { end: 0, ..span() });
    invalid(&n, "E_SPAN");
}

#[test]
fn rejects_missing_pins_undriven_bits_and_conflicting_drivers() {
    let mut n = circuit();
    for kind in [
        Buf {
            a: BitId(99),
            y: BitId(2),
        },
        Const0 { y: BitId(99) },
        Mux2 {
            sel: BitId(99),
            t: BitId(1),
            f: BitId(1),
            y: BitId(2),
        },
    ] {
        n.module.cells[1].kind = kind;
        assert_eq!(invalid(&n, "E_REF").span, Some(span()));
    }
    for id in [0, 1] {
        n.module.cells[1].kind = Const1 { y: BitId(id) };
        invalid(&n, "E_MULTIDRIVER");
    }
    n.module.cells.pop();
    assert_eq!(invalid(&n, "E_UNDRIVEN").span, Some(span()));
    n.module.ports.pop();
    invalid(&n, "E_UNDRIVEN");
    let mut n = circuit();
    n.module.ports[0].bits.push(BitId(0));
    invalid(&n, "E_MULTIDRIVER");
}

#[test]
fn builder_rejects_partial_design_and_reports_origin() {
    let mut b = BitBuilder::new("partial");
    b.add_bit_with_origin("floating", None, Some(span()))
        .unwrap();
    let e = b.finish().unwrap_err();
    assert_eq!(
        e.to_string(),
        "top.sv:2:1: E_UNDRIVEN: bit 0 (floating) has no driver"
    );
}

#[test]
fn register_feedback_and_control_policy() {
    let mut b = BitBuilder::new("state");
    let clk = b.add_bit("clk", None).unwrap();
    let rst = b.add_bit("rst", None).unwrap();
    let q = b.add_bit("q", None).unwrap();
    let d = b.add_bit("d", None).unwrap();
    b.add_port("clk", Direction::Input, vec![clk]);
    b.add_port("rst", Direction::Input, vec![rst]);
    b.add_port("q", Direction::Output, vec![q]);
    let reset = BitReset {
        kind: ResetKind::Async,
        rst,
        active: Polarity::Low,
        value: true,
    };
    let ff = Dff {
        d,
        q,
        clk,
        clk_edge: Edge::Negedge,
        reset: Some(reset),
        en: Some(d),
    };
    assert_eq!(ff.inputs().collect::<Vec<_>>(), [d, clk, rst, d]);
    assert_eq!(ff.output(), q);
    b.add_cell(ff, Some(span())).unwrap();
    b.add_cell(Not { a: q, y: d }, None).unwrap();
    let mut n = b.finish().unwrap();
    assert_eq!(n.validate().unwrap(), [CellId(1)]);
    assert_eq!(n.module.cells[1].kind, ff);
    let register = |clk, reset, en| Dff {
        d,
        q,
        clk,
        clk_edge: Edge::Posedge,
        reset,
        en,
    };
    n.module.cells[1].kind = register(clk, None, None);
    n.validate().unwrap();
    n.module.cells[1].kind = register(
        clk,
        Some(BitReset {
            rst: d,
            kind: ResetKind::Sync,
            ..reset
        }),
        Some(q),
    );
    n.validate().unwrap();
    for (kind, code) in [
        (register(d, None, None), "E_CLOCK"),
        (register(q, None, None), "E_CLOCK"),
        (
            register(clk, Some(BitReset { rst: d, ..reset }), None),
            "E_RESET",
        ),
        (
            register(clk, Some(BitReset { rst: q, ..reset }), None),
            "E_RESET",
        ),
        (register(clk, None, Some(BitId(99))), "E_REF"),
        (
            register(
                clk,
                Some(BitReset {
                    rst: BitId(99),
                    ..reset
                }),
                None,
            ),
            "E_REF",
        ),
        (register(BitId(99), None, None), "E_REF"),
    ] {
        n.module.cells[1].kind = kind;
        assert_eq!(invalid(&n, code).span, Some(span()));
    }
}

#[test]
fn direct_wiring_and_shared_output_loads() {
    let mut b = BitBuilder::new("fanout");
    let a = b.add_bit("a", None).unwrap();
    b.add_port("a", Direction::Input, vec![a]);
    b.add_port("y", Direction::Output, vec![a, a]);
    b.add_port("z", Direction::Output, vec![a]);
    assert!(b.finish().unwrap().validate().unwrap().is_empty());
}

#[test]
fn deep_reverse_chain_uses_iterative_ordering() {
    let mut b = BitBuilder::new("chain");
    let bits: Vec<_> = (0..=10000)
        .map(|i| b.add_bit(format!("n{i}"), None).unwrap())
        .collect();
    for pair in bits.windows(2).rev() {
        b.add_cell(
            Not {
                a: pair[0],
                y: pair[1],
            },
            None,
        )
        .unwrap();
    }
    b.add_cell(Const0 { y: bits[0] }, None).unwrap();
    let net = b.finish().unwrap();
    let order = net.validate().unwrap();
    assert_eq!(order, (0..=10000).rev().map(CellId).collect::<Vec<_>>());
}

use ir::{
    Bit, BitId, Direction, Instance, InstanceId, MappedModule, MappedNetlist, MappedPort,
    SourceSpan,
};
use techlib::{parse_liberty, validate_mapped, TechLibrary};

fn library() -> TechLibrary {
    parse_liberty(
        "edu",
        include_str!("../../../examples/techlib/educational.lib"),
    )
    .unwrap()
}

fn instance(id: u32, cell: &str, pins: &[(&str, u32)]) -> Instance {
    Instance {
        id: InstanceId(id),
        cell: cell.into(),
        pins: pins.iter().map(|&(p, b)| (p.into(), BitId(b))).collect(),
        span: None,
        origin: None,
    }
}

// Q feeds its own next-state cone. The instances are deliberately out of order.
fn design() -> MappedNetlist {
    MappedNetlist {
        library: "educational".into(),
        module: MappedModule {
            name: "top".into(),
            ports: vec![
                MappedPort {
                    name: "controls".into(),
                    direction: Direction::Input,
                    bits: vec![BitId(8), BitId(3)],
                },
                MappedPort {
                    name: "out".into(),
                    direction: Direction::Output,
                    bits: vec![BitId(7), BitId(5)],
                },
            ],
            bits: [3, 8, 4, 5, 6, 7]
                .map(|id| Bit {
                    id: BitId(id),
                    name: format!("n{id}"),
                    span: None,
                    origin: None,
                })
                .into(),
            instances: vec![
                instance(90, "DFFRN", &[("CK", 8), ("RN", 3), ("D", 6), ("Q", 7)]),
                instance(16, "HA", &[("A", 7), ("B", 4), ("S", 6), ("CO", 5)]),
                instance(4, "TIE1", &[("Y", 4)]),
            ],
        },
        ..Default::default()
    }
}

fn bad(edit: impl FnOnce(&mut MappedNetlist)) {
    let mut n = design();
    edit(&mut n);
    let e = validate_mapped(&n, &library()).unwrap_err();
    assert_eq!((e.layer, e.code), ("mapped", "E_MAP"));
}

#[test]
fn derives_area_and_output_order_across_state_feedback() {
    let mut net = design();
    let lib = library();
    let stats = validate_mapped(&net, &lib).unwrap();
    assert_eq!(stats.area, 7.5);
    assert_eq!(stats.combinational_order, [BitId(4), BitId(5), BitId(6)]);
    net.module.instances.reverse();
    assert_eq!(validate_mapped(&net, &lib).unwrap(), stats);
    net.module.instances[2].cell = "SDFFRN".into();
    net.module.instances[2].pins.insert("RN".into(), BitId(4));
    assert_eq!(validate_mapped(&net, &lib).unwrap().area, 7.75);
}

#[test]
fn document_references_and_drivers() {
    bad(|n| n.ir_version = "0".into());
    bad(|n| n.kind = "bit_netlist".into());
    bad(|n| n.library = "unknown".into());
    bad(|n| n.module.instances[2].id = InstanceId(16));
    bad(|n| n.module.bits.push(n.module.bits[0].clone()));
    bad(|n| n.module.ports[1].name = "controls".into());
    bad(|n| n.module.ports[0].bits.clear());
    bad(|n| n.module.ports[0].bits.push(BitId(8)));
    bad(|n| n.module.ports[1].bits.push(BitId(999)));
    bad(|n| n.module.instances[0].cell = "UNKNOWN".into());
    bad(|n| {
        n.module.instances.pop();
    });
    bad(|n| {
        n.module.instances[1].pins.remove("CO");
    });
    for (i, pin, id) in [
        (0, "CK", 4),
        (0, "RN", 6),
        (0, "D", 999),
        (0, "Q", 3),
        (1, "CO", 6),
        (1, "A", 6),
        (2, "VDD", 8),
    ] {
        bad(|n| {
            n.module.instances[i].pins.insert(pin.into(), BitId(id));
        });
    }
    for pin in ["CK", "RN", "D", "Q"] {
        bad(|n| {
            n.module.instances[0].pins.remove(pin);
        });
    }
}

#[test]
fn library_errors_spans_and_area_overflow() {
    let mut net = design();
    let mut lib = library();
    lib.cells[0].area = f64::NAN;
    assert_eq!(validate_mapped(&net, &lib).unwrap_err().code, "E_LIB");
    let mut lib = library();
    for c in &mut lib.cells {
        c.area = f64::MAX;
    }
    assert!(validate_mapped(&net, &lib)
        .unwrap_err()
        .message
        .contains("overflow"));
    let at = SourceSpan {
        file: "top.sv".into(),
        start: 1,
        end: 3,
        line: 1,
        column: 2,
    };
    net.module.instances[0].origin = Some(at.clone());
    net.module.instances[0].pins.remove("CK");
    assert_eq!(
        validate_mapped(&net, &library()).unwrap_err().span,
        Some(at)
    );
    net.module.instances[0].origin.as_mut().unwrap().line = 0;
    assert_eq!(
        validate_mapped(&net, &library()).unwrap_err().code,
        "E_SPAN"
    );
}

#[test]
fn extra_ff_output_is_checked_for_combinational_loops() {
    let mut lib = library();
    let cell = lib.cells.iter_mut().find(|c| c.name == "DFFRN").unwrap();
    // CK,D,RN in declaration order. Y initially depends only on RN.
    assert_eq!(cell.input_pins, ["CK", "D", "RN"]);
    cell.output_pins.push(techlib::OutputPinModel {
        name: "Y".into(),
        function: Some("00001111".into()),
    });
    let mut net = design();
    net.module.instances.pop();
    net.module.instances[0].pins.insert("Y".into(), BitId(4));
    validate_mapped(&net, &lib).unwrap();
    let cell = lib.cells.iter_mut().find(|c| c.name == "DFFRN").unwrap();
    cell.output_pins[1].function = Some("00110011".into());
    assert!(validate_mapped(&net, &lib)
        .unwrap_err()
        .message
        .contains("loop"));
}

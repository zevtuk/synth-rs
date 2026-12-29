use ir::{
    Polarity::{High, Low},
    SyncMemory,
};
use passes::{equiv::sat::Limits, sequential::step_event, BitLowerPass};

fn native(source: &str, top: &str) -> rtl_ir::ValidatedDesign {
    let ast = sv_frontend::parse_file("test.sv", source).unwrap();
    elaborate::typed_rtl(&ast, top, &[("test.sv", source)])
        .unwrap()
        .finish()
        .unwrap()
}

#[test]
fn macro_model_matches_memory_contract() {
    let src = include_str!("../../../benchmarks/r28/ram4x8.sv");
    let ast = sv_frontend::parse_file("model.sv", src).unwrap();
    let mut net = elaborate::elaborate_top(&ast, "SYNTH_RAM4X8_RF").unwrap();
    let id = |name: &str| {
        net.module
            .signals
            .iter()
            .find(|s| s.name == name)
            .unwrap()
            .id
    };
    net.module.memory = Some(SyncMemory {
        read_clock: id("RCLK"),
        write_clock: id("WCLK"),
        read_address: id("RA"),
        write_address: id("WA"),
        read_data: id("RD"),
        write_data: id("WD"),
        write_enable: id("WE"),
        entries: ["row0", "row1", "row2", "row3"].map(id).to_vec(),
    });
    assert_eq!(BitLowerPass::default().run(&net).unwrap().1.registers, 40);
    let mut bad = net.clone();
    bad.module.memory.as_mut().unwrap().entries.swap(0, 1);
    assert!(BitLowerPass::default().run(&bad).is_err());
    let m = net.module.memory.as_mut().unwrap();
    std::mem::swap(&mut m.read_clock, &mut m.write_clock);
    assert_eq!(net.validate().unwrap_err().code, "E_MEMORY");
}

#[test]
fn startup_requires_every_domain() {
    let src = include_str!("../../../benchmarks/r28/boot.sv");
    let design = native(src, "boot");
    let a = ("ca", "ra", High);
    let b = ("cb", "rb_n", Low);
    let attempt = |domains: &[(&str, &str, ir::Polarity)]| {
        rtl_lower::lower_with_domains(&design, domains, Limits::default())
    };
    for bad in [
        &[a][..],
        &[a, a, b],
        &[a, ("cb", "rb_n", High)],
        &[a, ("cb", "ra", Low)],
        &[a, b, ("d", "ra", High)],
    ] {
        assert_eq!(attempt(bad).unwrap_err().code, "E_RESET");
    }
    let broken = native(&src.replace("if(!rb_n) b<=1; else ", ""), "boot");
    assert_eq!(
        rtl_lower::lower_with_domains(&broken, &[a, b], Limits::default())
            .unwrap_err()
            .code,
        "E_RESET"
    );
    let (hw, proof) = attempt(&[a, b]).unwrap();
    assert_eq!(proof.len(), 2);
    let bits = BitLowerPass::default().run(&hw.net).unwrap().0;
    let plain = passes::sequential::lower_sync_controls(&bits, Limits::default())
        .unwrap()
        .0;
    let idle = [false, false, true, false, false];
    for net in [&bits, &plain] {
        for i in 0..4 {
            for schedule in [&[1, 2][..], &[2, 1], &[3], &[2, 2, 1]] {
                let mut state = vec![i & 1 != 0, i & 2 != 0];
                for edge in schedule {
                    let pins = [edge & 1 != 0, edge & 2 != 0, true, false, true];
                    state = step_event(net, &state, &idle, &pins).unwrap().state;
                }
                assert_eq!(
                    step_event(net, &state, &idle, &idle).unwrap().outputs,
                    [false, true]
                );
            }
        }
    }
}

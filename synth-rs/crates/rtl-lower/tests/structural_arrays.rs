use ir::SyncMemory;
use passes::{
    equiv::{compare_lowerings, sat::Limits},
    BitLowerPass,
};
use rtl_lower::Hardware;

fn native(src: &str, top: &str) -> rtl_ir::ValidatedDesign {
    let ast = sv_frontend::parse_file("bank.sv", src).unwrap();
    elaborate::typed_rtl(&ast, top, &[("bank.sv", src)])
        .unwrap()
        .finish()
        .unwrap()
}

fn each_frontend(src: &str, top: &str, check: impl Fn(Hardware)) {
    check(rtl_lower::lower(&native(src, top)).unwrap());
    #[cfg(feature = "slang")]
    {
        let rtl = slang_frontend::typed_rtl("bank.sv", src, top)
            .unwrap()
            .finish()
            .unwrap();
        check(rtl_lower::lower(&rtl).unwrap());
    }
}

#[test]
fn static_elements_match_flat_wiring_in_both_directions() {
    let flat = "module m(input [7:0] a,output [7:0] y); assign y={a[3:0],~a[7:4]}; endmodule";
    let ast = sv_frontend::parse_file("flat.sv", flat).unwrap();
    let reference = elaborate::elaborate_top(&ast, "m").unwrap();
    for bounds in ["2:3", "3:2"] {
        let src = format!(
            "module leaf(input [3:0] d, output [3:0] q); assign q=~d; endmodule
            module m(input [7:0] a,output [7:0] y);
            logic [3:0] rows [{bounds}];
            leaf u(.d(a[7:4]),.q(rows[2]));
            assign rows[3]=a[3:0];
            assign y={{rows[3],rows[2]}};
            endmodule"
        );
        each_frontend(&src, "m", |hw| {
            assert!(hw.rows.is_empty() && hw.srams.is_empty() && hw.memory_proof.is_none());
            compare_lowerings(&reference, &hw.net, Limits::default()).unwrap();
        });
    }
}

#[test]
fn structural_bank_matches_read_first_contract() {
    let src = include_str!("../../../benchmarks/r76/bank.sv");
    for source in [src.to_string(), src.replace("[0:3]", "[3:0]")] {
        each_frontend(&source, "dual", |hw| {
            let mut net = hw.net;
            // Only the test supplies the independent specification. The
            // structural implementation must not infer a RAM by shape alone.
            assert!(net.module.memory.is_none() && hw.rows.is_empty());
            let id = |name: &str| {
                net.module
                    .signals
                    .iter()
                    .find(|s| s.name == name)
                    .unwrap_or_else(|| panic!("missing {name}"))
                    .id
            };
            net.module.memory = Some(SyncMemory {
                read_clock: id("rclk"),
                write_clock: id("wclk"),
                write_enable: id("we"),
                read_address: id("ra"),
                write_address: id("wa"),
                write_data: id("wd"),
                read_data: id("rd"),
                entries: ["r0.q", "r1.q", "r2.q", "r3.q"].map(id).to_vec(),
            });
            let pass = BitLowerPass::default();
            assert_eq!(pass.run(&net).unwrap().1.registers, 40);
            net.module.memory.as_mut().unwrap().entries.swap(1, 2);
            net.validate().unwrap();
            assert!(pass.run(&net).is_err());
        });
    }
}

#[test]
fn reject_aliased_undriven_and_mixed_array_drivers() {
    for (extra, code) in [
        ("assign v[1'b0]=d;", "E_MULTIDRIVER"),
        ("leaf b(d,v[1'b0]);", "E_MULTIDRIVER"),
        ("assign v[i]=d;", "E_UNSUPPORTED"),
        ("always_ff @(posedge i) v[0]<=d;", "E_UNSUPPORTED"),
        ("assign v[1]=v[1];", "E_LOOP"),
    ] {
        let src = format!(
            "module leaf(input d,output q);assign q=d;endmodule
            module m(input d,i,output y); logic v[0:1];
            leaf a(d,v[0]); {extra} assign y=v[0]; endmodule"
        );
        let err = rtl_lower::lower(&native(&src, "m")).unwrap_err();
        assert_eq!(err.code, code, "{extra}: {err}");
    }
    let src = "module m(input d,output y); logic v[0:1]; assign v[0]=d; assign y=v[1]; endmodule";
    assert_eq!(
        rtl_lower::lower(&native(src, "m")).unwrap_err().code,
        "E_UNDRIVEN"
    );
}

#[test]
fn disjoint_slices_share_one_element_but_not_one_bit() {
    let src = "module m(input [3:0] d,output [3:0] y); logic [3:0] v[0:0];
        assign v[0][1:0]=d[3:2]; assign v[0][3:2]=d[1:0]; assign y=v[0]; endmodule";
    let flat = "module m(input [3:0] d,output [3:0] y); assign y={d[1:0],d[3:2]}; endmodule";
    let reference = rtl_lower::lower(&native(flat, "m")).unwrap();
    each_frontend(src, "m", |hw| {
        compare_lowerings(&reference.net, &hw.net, Limits::default()).unwrap();
    });
    let bad = src.replace("v[0][1:0]=d[3:2]", "v[1'b0][2:0]=d[3:1]");
    assert_eq!(
        rtl_lower::lower(&native(&bad, "m")).unwrap_err().code,
        "E_MULTIDRIVER"
    );
    #[cfg(feature = "slang")]
    {
        let rtl = slang_frontend::typed_rtl("bank.sv", &bad, "m")
            .unwrap()
            .finish()
            .unwrap();
        assert_eq!(rtl_lower::lower(&rtl).unwrap_err().code, "E_MULTIDRIVER");
    }
}

#[test]
fn bounded_dynamic_read_needs_every_row_and_exact_address() {
    let src = "module m(input i,d,output y); logic v[0:1]; assign v[0]=d; assign y=v[i]; endmodule";
    assert_eq!(
        rtl_lower::lower(&native(src, "m")).unwrap_err().code,
        "E_UNDRIVEN"
    );
    let wider = src.replace("v[0:1]", "v[0:3]");
    assert_eq!(
        rtl_lower::lower(&native(&wider, "m")).unwrap_err().code,
        "E_UNSUPPORTED"
    );
}

#[test]
fn bounded_wire_array_matches_mux() {
    let src = "module m(input i, input [3:0] d,output [1:0] y);
        wire [1:0] v[0:1]; assign v[0]=d[3:2]; assign v[1]=d[1:0]; assign y=v[i]; endmodule";
    let flat = "module m(input i, input [3:0] d,output [1:0] y);
        assign y=i ? d[1:0] : d[3:2]; endmodule";
    let reference = rtl_lower::lower(&native(flat, "m")).unwrap();
    each_frontend(src, "m", |hw| {
        compare_lowerings(&reference.net, &hw.net, Limits::default()).unwrap();
    });
}

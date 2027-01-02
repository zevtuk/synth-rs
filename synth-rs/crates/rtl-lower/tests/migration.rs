use ir::Polarity::{High, Low};
use passes::equiv::{compare_lowerings, sat::Limits};
use rtl_lower::{lower, lower_with_reset, Hardware};

fn native(src: &str, top: &str) -> rtl_ir::ValidatedDesign {
    let ast = sv_frontend::parse_file("test.sv", src).unwrap();
    elaborate::typed_rtl(&ast, top, &[("test.sv", src)])
        .unwrap()
        .finish()
        .unwrap()
}
fn parity(src: &str, top: &str) -> Hardware {
    let hw = lower(&native(src, top)).unwrap();
    let ast = sv_frontend::parse_file("test.sv", src).unwrap();
    let reference = elaborate::elaborate_top(&ast, top).unwrap();
    compare_lowerings(&reference, &hw.net, Limits::default()).unwrap();
    #[cfg(feature = "slang")]
    {
        let d = slang_frontend::typed_rtl("test.sv", src, top)
            .unwrap()
            .finish()
            .unwrap();
        let other = lower(&d).unwrap();
        compare_lowerings(&hw.net, &other.net, Limits::default()).unwrap();
    }
    hw
}
#[test]
fn compare_after_frontend_drop() {
    let mut owned = include_str!("../../../examples/and_gate.sv").to_string();
    let d = native(&owned, "and_gate");
    #[cfg(feature = "slang")]
    let imported = slang_frontend::typed_rtl("test.sv", &owned, "and_gate").unwrap();
    owned.clear();
    let hw = lower(&d).unwrap();
    assert_eq!(hw.bits.len(), 3);
    #[cfg(feature = "slang")]
    {
        let imported = imported.finish().unwrap();
        assert!(imported.to_string().contains("and_gate"));
        let other = lower(&imported).unwrap();
        assert_eq!(
            compare_lowerings(&hw.net, &other.net, Limits::default()).unwrap(),
            0
        );
    }
}
#[test]
fn missing_state_changed_update_and_budget_are_failures() {
    let src =
        "module m(input clk,d,en,output logic q); always_ff @(posedge clk) if(en) q<=d; endmodule";
    let net = lower(&native(src, "m")).unwrap().net;
    let changed = lower(&native(&src.replace("<=d", "<=~d"), "m"))
        .unwrap()
        .net;
    let unrelated = lower(&native(
        "module m(input clk,d,en,output logic q); assign q=d; endmodule",
        "m",
    ))
    .unwrap()
    .net;
    let error = compare_lowerings(&net, &changed, Limits::default()).unwrap_err();
    eprintln!("{error}");
    assert!(error.message.contains("replayed counterexample") && error.message.contains("Data("));
    let error = compare_lowerings(&net, &unrelated, Limits::default()).unwrap_err();
    assert!(error.message.contains("unmatched state"));
    let tiny = Limits {
        max_decisions: 0,
        ..Limits::default()
    };
    assert_eq!(
        compare_lowerings(&net, &changed, tiny).unwrap_err().code,
        "E_LIMIT"
    );
}
#[test]
fn cast_width_constants_and_signed_truncation() {
    parity(include_str!("../../../benchmarks/r11/casts.sv"), "casts");
    parity("module m(input signed [7:0] a,output signed [2:0] y,output [7:0] z); assign y=$signed(a); assign z=$signed(4'hf); endmodule","m");
    for bad in [
        "assign y=$signed(a,b);",
        "assign $unsigned(y)=a;",
        "assign y=$signed(1'bx);",
    ] {
        let src = format!("module m(input a,b,output y);{bad} endmodule");
        assert!(sv_frontend::parse_file("test.sv", &src).is_err());
        #[cfg(feature = "slang")]
        assert!(
            slang_frontend::typed_rtl("test.sv", &src, "m").is_err(),
            "{bad}"
        );
    }
}
#[test]
fn split_net_consumes_only_accessed_bits() {
    let src = "module m(input a,output y); wire [3:0] t; assign t[1]=a; assign y=t[1]; endmodule";
    let d = native(src, "m");
    let sig = d.design().instance(d.top()).unwrap().signals[2];
    let hw = lower(&d).unwrap();
    assert_eq!(hw.bits[&sig].keys().copied().collect::<Vec<_>>(), [1]);
    parity(src, "m");
    let bad = src.replace("y=t[1]", "y=t[2]");
    assert_eq!(lower(&native(&bad, "m")).unwrap_err().code, "E_UNDRIVEN");
}
#[test]
fn child_outputs_drive_disjoint_parent_lanes() {
    let src = "module leaf(input [1:0] a, output [1:0] q); assign q=~a; endmodule
module m(input [3:0] a, output wire [3:0] y);
 leaf lo(.a(a[3:2]), .q(y[1:0]));
 leaf hi(.a(a[1:0]), .q(y[3:2]));
endmodule";
    // The direct elaborator only accepts whole child output connections.
    // Check both Typed RTL producers against an independent flat description.
    let flat = "module m(input [3:0] a,output [3:0] y); assign y=~{a[1:0],a[3:2]}; endmodule";
    let ast = sv_frontend::parse_file("flat.sv", flat).unwrap();
    let reference = elaborate::elaborate_top(&ast, "m").unwrap();
    let hw = lower(&native(src, "m")).unwrap();
    compare_lowerings(&reference, &hw.net, Limits::default()).unwrap();
    #[cfg(feature = "slang")]
    {
        let d = slang_frontend::typed_rtl("test.sv", src, "m")
            .unwrap()
            .finish()
            .unwrap();
        compare_lowerings(&reference, &lower(&d).unwrap().net, Limits::default()).unwrap();
    }
    let overlap = src.replace("y[3:2]", "y[2:1]");
    let err = lower(&native(&overlap, "m")).unwrap_err();
    assert_eq!(err.code, "E_MULTIDRIVER");
    assert_eq!(err.span.unwrap().file.as_ref(), "test.sv");
}

#[test]
fn coverage_and_read_before_write() {
    parity(
        "module m(input a,b,output logic y);always_comb case(a) 0:y=b; 1:y=~b; endcase endmodule",
        "m",
    );
    for (code, body) in [
        ("E_LATCH", "always_comb begin y=y^a; y=b; end"),
        ("E_LATCH", "always_comb case(a) 0:y=b; endcase"),
        ("E_UNSUPPORTED", "always @* y=0;"),
        (
            "E_RESET",
            "always_ff @(posedge a or negedge b) if(b) y<=0; else y<=1;",
        ),
        (
            "E_RESET",
            "always_ff @(posedge a or negedge b) if(!b) y<=a; else y<=1;",
        ),
    ] {
        let src = format!("module m(input a,b,output logic y); {body} endmodule");
        assert_eq!(lower(&native(&src, "m")).unwrap_err().code, code);
    }
}
#[test]
fn asynchronous_event_order_preserves_swap_and_priority() {
    let src = include_str!("../../../benchmarks/r0/ordering.sv");
    let reset_first = parity(src, "ordering");
    let reversed = src.replace(
        "negedge rst_n or posedge clk",
        "posedge clk or negedge rst_n",
    );
    assert_ne!(src, reversed);
    let clock_first = parity(&reversed, "ordering");
    assert_eq!(
        compare_lowerings(&reset_first.net, &clock_first.net, Limits::default()).unwrap(),
        2
    );
}

#[test]
fn memory_mapping_and_rejected_forms() {
    let src = include_str!("../../../examples/memory.sv");
    let hw = parity(src, "memory");
    let proof = hw.memory_proof.as_ref().unwrap();
    assert_eq!(proof.proof, passes::ProofStatus::Equivalent);
    assert_eq!(proof.registers, 8 * 8 + 8);
    let tiny = Limits {
        max_decisions: 0,
        ..Limits::default()
    };
    let error = rtl_lower::lower_with_limits(&native(src, "memory"), tiny).unwrap_err();
    assert_eq!(error.code, "E_LIMIT");
    let span = error.span.unwrap();
    assert_eq!(span.file.as_ref(), "test.sv");
    assert!(src
        .lines()
        .nth(span.line as usize - 1)
        .unwrap()
        .contains("mem ["));
    let rows = &hw.net.module.memory.as_ref().unwrap().entries;
    assert_eq!(hw.rows.len(), 8);
    for ((_, address), id) in hw.rows {
        assert_eq!(rows[address as usize], id);
    }
    for bad in [
        src.replace("posedge", "negedge"),
        src.replace("if (we)", "if (we && clk)"),
        src.replace("rd <= mem[ra]", "if (we) rd <= mem[ra]"),
    ] {
        assert_eq!(lower(&native(&bad, "memory")).unwrap_err().code, "E_MEMORY");
    }
}
#[test]
fn reset_proof_blocks_unsafe_or_inconclusive_results() {
    let src = "module m(input clk,rst,en,d,output y);
 reg valid=0,payload=1; assign y=valid & payload;
 always @(posedge clk) if(rst) valid<=0; else begin
 valid<=en; if(en) payload<=d; end endmodule";
    let d = native(src, "m");
    let (_, proof) = lower_with_reset(&d, "rst", High, Limits::default()).unwrap();
    assert_eq!(proof.guard.as_deref(), Some("valid"));
    let stale = native(&src.replace("if(en)", "if(!en)"), "m");
    let err = lower_with_reset(&stale, "rst", High, Limits::default()).unwrap_err();
    assert!(err.message.contains("Step replayed"));
    let tail = "module m(input clk,rst,en,d,output y); reg a=0,b=1; assign y=a^b;
 always @(posedge clk) begin if(en) a<=d; b<=d; if(!rst) begin a<=0; a<=1; end end endmodule";
    let d = native(tail, "m");
    let (hw, proof) = lower_with_reset(&d, "rst", Low, Limits::default()).unwrap();
    assert_eq!(proof.active, Low);
    let ast = sv_frontend::parse_file("test.sv", tail).unwrap();
    let (direct, _) =
        elaborate::elaborate_with_reset(&ast, "m", "rst", Low, Limits::default()).unwrap();
    compare_lowerings(&direct, &hw.net, Limits::default()).unwrap();
    for port in ["clk", "rst", "en", "missing", "y"] {
        assert_eq!(
            lower_with_reset(&d, port, High, Limits::default())
                .unwrap_err()
                .code,
            "E_RESET"
        );
    }
    let tiny = Limits {
        max_decisions: 0,
        ..Limits::default()
    };
    assert_eq!(
        lower_with_reset(&d, "rst", Low, tiny).unwrap_err().code,
        "E_LIMIT"
    );
}
#[cfg(feature = "slang")]
#[test]
fn slang_rejects_errors_and_unsupported_hardware() {
    for (src, code) in [
        (
            "module m(output y);assign y=1'bx & 1'b0;endmodule",
            "E_UNSUPPORTED",
        ),
        ("module m(output y);assign y='z;endmodule", "E_UNSUPPORTED"),
        (
            "module m(input a,output y); assign y=; endmodule",
            "E_SLANG",
        ),
        (
            "module m(output logic y);initial y=0; endmodule",
            "E_UNSUPPORTED",
        ),
        (
            "module m(input a,output y); assign #2 y=a; endmodule",
            "E_UNSUPPORTED",
        ),
    ] {
        let e = slang_frontend::typed_rtl("bad.sv", src, "m").err().unwrap();
        assert_eq!(e.code, code);
        assert_eq!(e.span.unwrap().file.as_ref(), "bad.sv");
    }
}

#[test]
fn static_unpacked_wire_lanes() {
    let src = "module m(input [5:0] a,output wire [5:0] y);
 wire [0:2] w[2:3];
 for(genvar i=0;i<2;i++) begin:rows
 for(genvar j=0;j<3;j+=1) begin:cols
 assign w[2+i][j]=a[i*3+j];
 end
 assign y[i*3+:3]=w[2+i];
 end
 endmodule";
    let hw = parity(src, "m");
    assert!(hw.rows.is_empty());
    parity(
        "module m(input [3:0] d,output [3:0] y); assign y={{0{1'b0}},d}; endmodule",
        "m",
    );
    for (body, code) in [
        ("assign w[0][1]=a;assign y=w[0];", "E_UNDRIVEN"),
        // A bounded read now checks every selectable lane for a driver.
        ("assign w[0]=1;assign y=w[a];", "E_UNDRIVEN"),
        (
            "assign w[1]=1;assign w[1]=0;assign y=w[1];",
            "E_MULTIDRIVER",
        ),
    ] {
        let src = format!("module m(input a,output [1:0] y); wire [1:0] w[1:0]; {body} endmodule");
        assert_eq!(lower(&native(&src, "m")).unwrap_err().code, code);
    }
}

#[test]
fn shared_read_is_reevaluated_after_each_write() {
    use rtl_ir::*;
    let mut d = Design::new().unwrap();
    let file = d.add_file("ordered.sv", b"x").unwrap();
    let span = d.add_span(file, 0, 1).unwrap();
    let owner = d.add_instance(None, "m", "m", span).unwrap();
    let bit = d.add_packed(1, false, &[], span).unwrap();
    let mut signal = |name: &str, direction| {
        let id = d
            .add_signal(owner, name, SignalKind::Variable, bit, None, span)
            .unwrap();
        d.add_port(
            owner,
            Port {
                name: name.into(),
                direction,
                signal: id,
                span,
            },
        )
        .unwrap();
        id
    };
    let a = signal("a", PortDirection::Input);
    let b = signal("b", PortDirection::Input);
    let x = signal("x", PortDirection::Output);
    let y = signal("y", PortDirection::Output);
    let z = signal("z", PortDirection::Output);
    let ra = d.add_expr(bit, ExprKind::Read(a), span).unwrap();
    let rb = d.add_expr(bit, ExprKind::Read(b), span).unwrap();
    let shared = d.add_expr(bit, ExprKind::Read(x), span).unwrap();
    let mut writes = vec![];
    for (dst, value) in [(x, ra), (y, shared), (x, rb), (z, shared)] {
        let target = d.add_lvalue(bit, Target::Signal(dst), span).unwrap();
        writes.push(
            d.add_stmt(
                owner,
                StmtKind::Assign {
                    kind: AssignmentKind::Blocking,
                    target,
                    value,
                },
                span,
            )
            .unwrap(),
        );
    }
    let body = d.add_stmt(owner, StmtKind::Block(writes), span).unwrap();
    d.add_process(Process {
        owner,
        kind: ProcessKind::AlwaysComb,
        events: vec![],
        body,
        span,
    })
    .unwrap();
    let hw = lower(&d.finish().unwrap()).unwrap();
    let reference = lower(&native(
        "module m(input a,b,output x,y,z); assign x=b;assign y=a;assign z=b;endmodule",
        "m",
    ))
    .unwrap();
    compare_lowerings(&reference.net, &hw.net, Limits::default()).unwrap();
}

#[test]
fn constant_select_removes_only_unobservable_floating_data() {
    let src = "module m(input [1:0] a, output [1:0] y);
        wire [1:0] missing;
        wire [1:0] unused;
        wire select;
        assign y=select ? missing : a;
        assign unused=~missing;
        assign select=1'b0;
        endmodule";
    let reference = native(
        "module m(input [1:0] a, output [1:0] y); assign y=a; endmodule",
        "m",
    );
    let expected = lower(&reference).unwrap();
    let check = |design: rtl_ir::ValidatedDesign| {
        let hw = lower(&design).unwrap();
        hw.net.validate().unwrap();
        compare_lowerings(&expected.net, &hw.net, Limits::default()).unwrap();
        let module = &hw.net.module;
        assert!(!module
            .signals
            .iter()
            .any(|s| s.name == "missing" || s.name == "unused"));
        for &id in &design.design().instance(design.top()).unwrap().signals {
            if matches!(
                design.design().signal(id).unwrap().name.as_str(),
                "missing" | "unused"
            ) {
                assert!(!hw.bits.contains_key(&id));
            }
        }
    };
    check(native(src, "m"));
    #[cfg(feature = "slang")]
    check(
        slang_frontend::typed_rtl("test.sv", src, "m")
            .unwrap()
            .finish()
            .unwrap(),
    );

    for sel in ["1'b1", "a[0]"] {
        let design = native(&src.replace("1'b0", sel), "m");
        let err = lower(&design).unwrap_err();
        assert_eq!(err.code, "E_UNDRIVEN");
        assert!(err.message.contains("missing"));
    }
}

#![cfg(feature = "slang")]
use passes::equiv::{compare_lowerings, sat::Limits};
use rtl_ir::IrError;
fn import(source: &str, top: &str) -> Result<rtl_lower::Hardware, IrError> {
    rtl_lower::lower(&slang_frontend::typed_rtl("profile.sv", source, top)?.finish()?)
}

fn prove(src: &str, flat: &str, top: &str, names: &[(&str, &str)], bits: usize) {
    let ast = sv_frontend::parse_file("expanded.sv", flat).unwrap();
    let mut reference = elaborate::elaborate_top(&ast, top).unwrap();
    for signal in &mut reference.module.signals {
        if let Some((_, actual)) = names.iter().find(|(name, _)| signal.name == *name) {
            signal.name = actual.to_string();
        }
    }
    let mut hw = import(src, top).unwrap();
    if top == "store" {
        hold_disabled(&mut reference);
        hold_disabled(&mut hw.net);
    }
    assert_eq!(
        compare_lowerings(&reference, &hw.net, Limits::default()).unwrap(),
        bits
    );
}

#[test]
fn channels() {
    prove(
        include_str!("../../../benchmarks/r20/channels.sv"),
        include_str!("../../../benchmarks/r20/expanded.sv"),
        "channels",
        &[
            ("first", "u.lanes[0].value"),
            ("second", "u.lanes[1].value"),
        ],
        4,
    );
}
#[test]
fn wiring() {
    // Both .a and .* must resolve to the nearest generate-scope declaration.
    prove(
        "module gate_pair(input a,b,output y);assign y=a^b;endmodule
         module shadow(input a,b,output y);
           if (1) begin: local_scope
             wire a=~b;
             gate_pair u(.a,.*);
           end
         endmodule",
        "module shadow(input a,b,output y);assign y=1'b1;endmodule",
        "shadow",
        &[],
        0,
    );
    prove(include_str!("../../../benchmarks/r21/wiring.sv"),"module wiring(input [3:0] a,input [3:0] b,output [3:0] y,output [7:0] gates);
    wire p=a[3];wire q=b[0];assign y=~(a^b);assign gates={!p,p,p==q,!(p|q),!(p&q),p!=q,p|q,p&q};endmodule","wiring",&[],0);
}
#[test]
fn row_lane_and_read_port_miter() {
    prove(
        include_str!("../../../benchmarks/r22/store.sv"),
        include_str!("../../../benchmarks/r22/expanded.sv"),
        "store",
        &[],
        80,
    );
}
#[test]
fn domains() {
    prove(
        include_str!("../../../benchmarks/r23/domains.sv"),
        include_str!("../../../benchmarks/r23/expanded.sv"),
        "domains",
        &[("first", "u.q"), ("second", "v.q")],
        2,
    );
}
#[test]
fn decoder() {
    prove(include_str!("../../../benchmarks/r24/decode.sv"),"module decode(input [3:0] a,output [1:0] y,output match,miss);assign y=a[3]?2'd1:a[2]&&!a[0]?2'd2:2'd0;assign match=a==9||a==13;assign miss=a!=6&&a!=14;endmodule","decode",&[],0);
}

// The ordinary miter compares even the D pin of a disabled cell. For a
// memory transition compare effective next state, retaining the enable
// pin comparison and the original clock and reset checks.
fn hold_disabled(net: &mut ir::WordNetlist) {
    use ir::{CellId, CellKind, SignalId};
    let m = &mut net.module;
    let mut sid = m.signals.iter().map(|s| s.id.0).max().unwrap();
    let mut cid = m.cells.iter().map(|c| c.id.0).max().unwrap();
    let mut muxes = vec![];
    for cell in &mut m.cells {
        if let CellKind::Dff {
            q,
            d,
            en: Some(sel),
            ..
        } = &mut cell.kind
        {
            let mut signal = m.signals.iter().find(|s| s.id == *q).unwrap().clone();
            sid += 1;
            cid += 1;
            signal.id = SignalId(sid);
            signal.name = format!("effective_{sid}");
            muxes.push(ir::Cell {
                id: CellId(cid),
                kind: CellKind::Mux {
                    sel: *sel,
                    t: *d,
                    f: *q,
                    y: signal.id,
                },
                span: None,
                origin: None,
            });
            *d = signal.id;
            m.signals.push(signal);
        }
    }
    m.cells.extend(muxes);
}

#[test]
fn negative_inventory() {
    for (src,code) in [
        (r#"module m(input a,output y);assign y=a;endmodule
// synthesis translate_off
initial $display("diagnostic");"#,"E_UNSUPPORTED"),
        ("module m(input clk,input [12:0] a,input d,output y);logic mem[0:8191];always_ff @(posedge clk) mem[a]<=d;assign y=mem[a];endmodule","E_LIMIT"),
        ("module m(input [14:0] a,output logic y);always_comb casez(a)15'b???????????????:y=1;default:y=0;endcase endmodule","E_LIMIT"),
        ("interface b;logic d;modport r(input d);endinterface module chip(b.r p);assign p.d=1;endmodule module m(input a,output y);b bus();chip c(bus);assign y=bus.d;endmodule","E_SLANG"),
        ("interface b;logic d;endinterface module m(input a,output y);b bus();assign bus.d=a;assign bus.d=~a;assign y=bus.d;endmodule","E_MULTIDRIVER"),
        ("interface b;logic d;endinterface module m(input a,output y);virtual b v;assign y=a;endmodule","E_UNSUPPORTED"),
        ("module c(input a,output y);assign y=a;endmodule module m(input a,output y); c u(.a(),.y(y));endmodule","E_UNSUPPORTED"),
        ("module m(input a,output y);bufif1 u(y,a,a);endmodule","E_UNSUPPORTED"),
        ("module m(input a,output y);not (strong1,strong0) u(y,a);endmodule","E_UNSUPPORTED"),
        ("module m(input a,output y);wire x;not u(x,a);buf v(x,a);assign y=x;endmodule","E_MULTIDRIVER"),
        ("module m(input clk,a,b,d,output y);logic mem[0:1];always_ff @(posedge clk) mem[a]<=d; always_ff @(posedge b) mem[a]<=a;assign y=mem[a];endmodule","E_MULTIDRIVER"),
        ("module m(input a,b,d,output logic y);always @(posedge a or posedge b) y<=d;endmodule","E_RESET"),
        ("module m(input a,output y);assign y=1'bx;endmodule","E_UNSUPPORTED"),
        ("module m(input a,output y);assign y=1'b0 & 1'bx;endmodule","E_UNSUPPORTED"),
        ("module m(input a,output y); (* full_case *) wire t=a;assign y=t;endmodule","E_UNSUPPORTED"),
        ("module m(input a,output y); (* keep *) wire t=a;assign y=t;endmodule","E_UNSUPPORTED"),
        ("module m(input a,output y);\n// synthesis translate_off\nassign y=~a;\n// synthesis translate_on\nassign y=a;endmodule","E_UNSUPPORTED"),
        ("module m(input a,output logic y);always_comb casez(a)1'bx:y=0;default:y=a;endcase endmodule","E_UNSUPPORTED"),
        ("module m(input a,output logic y);always_comb unique casez(a)1'b?:y=0;1'b1:y=a;endcase endmodule","E_UNSUPPORTED"),
        ("module m(input a,b,output logic y);logic q=1;always_ff @(posedge a)q<=0;always_ff @(posedge b)y<=q;endmodule","E_RESET"),
    ]{
        let err=import(src,"m").unwrap_err();
        assert_eq!(err.code,code,"{src}: {err}");
        assert!(err.span.is_some(),"{src}");
    }
}

#[test]
fn rom_image_and_malformed_inputs() {
    let tmp = std::env::temp_dir().join(format!("synth-rs-rom-{}", std::process::id()));
    std::fs::create_dir(&tmp).unwrap();
    let path = tmp.join("rom.sv");
    let source = include_str!("../../../benchmarks/r22/rom.sv");
    let compile = || slang_frontend::typed_rtl(path.to_str().unwrap(), source, "rom");
    for text in ["00", "00 01 zz 03", "00 01 100 03", "00 01 02 03 04"] {
        std::fs::write(tmp.join("data.hex"), text).unwrap();
        assert_eq!(compile().err().unwrap().code, "E_MEMORY");
    }
    std::fs::write(
        tmp.join("data.hex"),
        include_str!("../../../benchmarks/r22/data.hex"),
    )
    .unwrap();
    let hw = rtl_lower::lower(&compile().unwrap().finish().unwrap()).unwrap();
    let ast = sv_frontend::parse_file(
        "ref.sv",
        "module rom(input [1:0] addr,output [7:0] y);
        assign y=addr==0?8'd0:addr==1?8'd31:addr==2?8'd165:8'd255;endmodule",
    )
    .unwrap();
    let reference = elaborate::elaborate_top(&ast, "rom").unwrap();
    compare_lowerings(&reference, &hw.net, Limits::default()).unwrap();
    std::fs::remove_dir_all(tmp).unwrap();
}

#[test]
fn event_schedule() {
    use passes::sequential::step_event;
    let hw = import(
        include_str!("../../../benchmarks/r23/domains.sv"),
        "domains",
    )
    .unwrap();
    let (bits, _) = passes::BitLowerPass::default().run(&hw.net).unwrap();
    assert!(step_event(&bits, &[], &[], &[]).is_err());
    for i in 0u32..1024 {
        let [ca, cb, ra, rb, en, set, clear, d, a, b] =
            std::array::from_fn(|bit| i & (1 << bit) != 0);
        let input = [ca, cb, ra, rb, en, set, clear, d];
        let inactive = [false, false, ra, rb, en, set, clear, d];
        let start = step_event(&bits, &[a, b], &[false; 8], &inactive).unwrap();
        let (a, b) = (a && !ra, b && !rb);
        assert_eq!(start.outputs, [a, b]);
        let next = step_event(&bits, &start.state, &inactive, &input).unwrap();
        let x = if ca {
            !ra && !clear && (set || if en { d } else { a })
        } else {
            a
        };
        let y = if cb {
            !rb && !set && (clear || if en { a } else { b })
        } else {
            b
        };
        assert_eq!(next.outputs, [x, y]);
        let release = step_event(&bits, &next.state, &input, &[false; 8]).unwrap();
        assert_eq!(release.outputs, [x, y]);
    }
}

#[test]
fn explicit_modport_views() {
    let reference = include_str!("../../../benchmarks/r27/ref_computed.sv");
    for src in [
        include_str!("../../../benchmarks/r27/views.sv"),
        include_str!("../../../benchmarks/r27/computed.sv"),
    ] {
        prove(src, reference, "views", &[], 0);
    }
}

#[test]
fn resolved_readback() {
    prove(
        "module tap(inout wire b,output y);assign y=b;endmodule
         module m(input wire a,output y);tap u(a,y);endmodule",
        "module m(input a,output y);assign y=a;endmodule",
        "m",
        &[],
        0,
    );
    prove(
        "module m(input [0:1] a,input [1:0] b,output [1:0] y);
         triand [0:1] w;assign w=a;assign w=b;assign y=w;endmodule",
        "module m(input [1:0] a,b,output [1:0] y);assign y=a&b;endmodule",
        "m",
        &[],
        0,
    );
    prove(
        include_str!("../../../benchmarks/r27/buses.sv"),
        "module buses(input [1:0] a,b,c,output [1:0] requests,grants,x,y);
        assign requests=a|b|c;assign grants=~a & ~b & c;
        assign x=requests ^ {grants[0],grants[1]};assign y=x;endmodule",
        "buses",
        &[],
        0,
    );
    prove(
        "module leaf(input a,inout trior b); assign b=a;endmodule
         module relay(input a,inout wor b);leaf u(a,b);endmodule
         module tap(inout wor b,output y);assign y=b;endmodule
         module m(input a,c,d,output y);wor b=c;relay u(a,b);buf g(b,d);tap t(b,y);endmodule",
        "module m(input a,c,d,output y); assign y=a|c|d;endmodule",
        "m",
        &[],
        0,
    );
    prove(
        "module drive(input a,inout wire b);assign b=a;endmodule
         module m(input a,output y);wire b;drive u(a,b);assign y=b;endmodule",
        "module m(input a,output y);assign y=a;endmodule",
        "m",
        &[],
        0,
    );
}

#[test]
fn reject_ambiguous_buses() {
    for (src,code) in [
        ("module m(inout wire b,output y);assign y=b;endmodule","E_UNSUPPORTED"),
        ("module m(input a,output y);wor b;assign y=b;endmodule","E_UNSUPPORTED"),
        ("module m(input a,output y);wor b;assign b=b|a;assign y=b;endmodule","E_LOOP"),
        ("module m(input a,output y);wand [1:0] b;assign b[0]=a;assign y=b[0];endmodule","E_UNSUPPORTED"),
        ("module m(input a,output y);wor b;assign b=a?1'b1:1'bz;assign y=b;endmodule","E_UNSUPPORTED"),
        ("module c(inout wor b,input a);assign b=a;endmodule module m(input a,output y);wand b;c u(b,a);assign y=b;endmodule","E_UNSUPPORTED"),
        ("module c(inout wire b,input a);assign b=a;endmodule module m(input a,output y);wire b;c u(b,a);assign b=~a;assign y=b;endmodule","E_MULTIDRIVER"),
    ] {
        let err=import(src,"m").unwrap_err();
        assert_eq!(err.code,code,"{src}: {err}");
        assert!(err.span.is_some(),"{src}");
    }
}

#[test]
fn shared_modport() {
    prove(
        include_str!("../../../benchmarks/r27/shared.sv"),
        include_str!("../../../benchmarks/r27/ref_shared.sv"),
        "shared",
        &[],
        0,
    );
}

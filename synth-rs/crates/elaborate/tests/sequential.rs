use elaborate::{elaborate, elaborate_top};
use ir::{CellKind, Edge, Polarity, ResetKind};
use sv_frontend::parse_file;

#[test]
fn register_controls_survive_flattening() {
    let file = parse_file("bank.sv", include_str!("fixtures/bank.sv")).unwrap();
    let net = elaborate_top(&file, "bank").unwrap();
    assert_eq!(net, elaborate_top(&file, "bank").unwrap());
    let m = &net.module;
    assert_eq!(m.ports.len(), 6);
    assert_eq!(net.validate().unwrap().len() + 4, m.cells.len());
    let mut names = vec![];
    for cell in &m.cells {
        if let CellKind::Dff {
            q,
            clk,
            clk_edge,
            reset,
            en,
            ..
        } = &cell.kind
        {
            assert_eq!(*clk, m.ports[0].signal);
            let name = m.signals[q.0 as usize].name.as_str();
            names.push(name);
            let rst = reset.as_ref().unwrap();
            if *clk_edge == Edge::Posedge {
                assert_eq!(rst.kind, ResetKind::Async);
                assert_eq!(rst.active, Polarity::Low);
                assert_eq!(rst.rst, m.ports[1].signal);
                assert_eq!(
                    rst.value,
                    if name.contains("first") {
                        "0001"
                    } else {
                        "0010"
                    }
                );
                assert_eq!(*en, Some(m.ports[3].signal));
            } else {
                assert_eq!(rst.kind, ResetKind::Sync);
                assert_eq!(rst.active, Polarity::High);
                assert_eq!(rst.rst, m.ports[2].signal);
                assert_eq!(rst.value, if name == "c" { "1111" } else { "0000" });
                assert!(en.is_some());
            }
        }
    }
    assert_eq!(
        names,
        ["stages[0].first.u.q", "stages[1].second.u.q", "c", "r"]
    );
}

#[test]
fn nonblocking_reads_sample_old_state_and_last_write_wins() {
    let src="module m(input clk,d,output logic a,b);always_ff @(posedge clk) begin a<=d; b<=a; a<=b; end endmodule";
    let n = elaborate(&parse_file("swap", src).unwrap()).unwrap();
    let a = n.module.ports[2].signal;
    let b = n.module.ports[3].signal;
    for cell in &n.module.cells {
        let CellKind::Dff {
            d,
            q,
            reset: None,
            en: None,
            ..
        } = cell.kind
        else {
            panic!()
        };
        assert!(d == a && q == b || d == b && q == a);
    }
    assert_eq!(n.module.cells.len(), 2);
}

#[test]
fn active_high_async_and_active_low_sync() {
    for (event, guard, kind, active) in [
        (", posedge rst", "rst", ResetKind::Async, Polarity::High),
        ("", "~rst", ResetKind::Sync, Polarity::Low),
    ] {
        let src=format!("module m(input clk,rst,d,output logic q);always_ff @(negedge clk{event}) if({guard}) q<='1;else q<=d;endmodule");
        let net = elaborate(&parse_file("reset", &src).unwrap()).unwrap();
        assert!(net.module.cells.iter().any(|c| matches!(&c.kind,CellKind::Dff{reset:Some(r),clk_edge:Edge::Negedge,..} if r.kind==kind && r.active==active && r.value=="1")));
    }
}

#[test]
fn reject_illegal_sequential_controls() {
    for (body,code) in [
        ("always_ff @(posedge (clk & d)) q<=d;","E_CLOCK"),
        ("wire g;assign g=clk;always_ff @(posedge g) q<=d;","E_CLOCK"),
        ("always_ff @(posedge clk) q=d;","E_STATE"),
        ("always_ff @(posedge clk) q<=d; assign q=d;","E_MULTIDRIVER"),
        ("always_ff @(posedge clk or negedge rst) if(rst) q<=0;else q<=d;","E_RESET"),
        ("always_ff @(posedge clk or posedge rst) if(d) q<=0;else q<=d;","E_RESET"),
        ("always_ff @(posedge clk or posedge rst) if(rst) q<=d;else q<=0;","E_RESET"),
        ("wire r;assign r=rst;always_ff @(posedge clk or posedge r) if(r) q<=0;else q<=d;","E_RESET"),
        ("always_ff @(posedge clk or negedge clk) if(!clk) q<=0;else q<=d;","E_RESET"),
        ("always_ff @(posedge clk or posedge rst) if(rst) q<=0;else begin q<=d;x<=d;end logic x;","E_RESET")
    ]{
        let src=format!("module m(input clk,rst,d,output logic q);\n{body}\nendmodule");
        let err=elaborate(&parse_file("bad.sv",&src).unwrap()).unwrap_err();
        assert_eq!(err.code,code,"{body} {err}");
        assert_eq!(err.span.line,2);
    }
}

#[test]
fn explicit_reset_levels_and_shadowed_clock() {
    for guard in ["rst_n == 1'b0", "1'b1 != rst_n"] {
        let src=format!("module m(input clk,rst_n,d,output reg q);always_ff @(posedge clk or negedge rst_n) if({guard}) q<=0;else q<=d;endmodule");
        let n = elaborate(&parse_file("levels", &src).unwrap()).unwrap();
        assert!(n
            .module
            .cells
            .iter()
            .any(|c| matches!(&c.kind,CellKind::Dff{reset:Some(r),..} if r.active==Polarity::Low)));
    }
    let src="module m(input clk,d,output reg q); if(1) begin localparam clk=0; always_ff @(posedge clk) q<=d; end endmodule";
    assert_eq!(
        elaborate(&parse_file("shadow", src).unwrap())
            .unwrap_err()
            .code,
        "E_CLOCK"
    );
}

#[test]
fn clocked_always_uses_guard_to_resolve_event_order() {
    for keyword in ["always", "always_ff"] {
        for events in ["negedge rst or posedge clk", "posedge clk, negedge rst"] {
            let src=format!("module m(input clk,rst,d,output reg q); {keyword} @({events}) if (~rst) q<=0; else q<=d; endmodule");
            let net = elaborate(&parse_file("order.sv", &src).unwrap()).unwrap();
            let m = &net.module;
            assert!(m.cells.iter().any(|c| matches!(&c.kind, CellKind::Dff {
                clk, clk_edge:Edge::Posedge, reset:Some(r), ..
            } if *clk==m.ports[0].signal && r.rst==m.ports[1].signal && r.kind==ResetKind::Async && r.active==Polarity::Low)));
        }
    }
    let child="module m(input clk,rst,d,output reg q); always @(negedge rst or posedge clk) if (!rst) q<=0; else q<=d; endmodule";
    let src = format!("{child} module top(input a,d,output q); m u(a,a,d,q); endmodule");
    assert_eq!(
        elaborate_top(&parse_file("alias", &src).unwrap(), "top")
            .unwrap_err()
            .code,
        "E_RESET"
    );
    for (bad, code) in [
        ("if (rst) q<=0; else q<=d;", "E_RESET"),
        ("if (!rst) q<=d; else q<=0;", "E_RESET"),
        ("if (!rst) q<=0; else q=d;", "E_STATE"),
    ] {
        let src = child.replace("if (!rst) q<=0; else q<=d;", bad);
        assert_eq!(
            elaborate(&parse_file("bad", &src).unwrap())
                .unwrap_err()
                .code,
            code
        );
    }
}

use elaborate::{elaborate_with_reset, ElaborateError};
use ir::{CellKind, Polarity, ResetKind};
use passes::{equiv::sat::Limits, sequential::ResetProof};
use sv_frontend::parse_file;

fn qualify(
    body: &str,
    port: &str,
    active: Polarity,
    limits: Limits,
) -> Result<(ir::WordNetlist, ResetProof), ElaborateError> {
    let src = format!("module m(input clk,rst,en,d,output y); {body} endmodule");
    let file = parse_file("init.sv", &src).unwrap();
    elaborate_with_reset(&file, "m", port, active, limits)
}

const TAIL: &str = "reg a=0,b=1; assign y=a^b;
    always @(posedge clk) begin
        if(en) a<=d;
        b<=d;
        if (!rst) begin a<=0; a<=1; end
    end";

#[test]
fn final_override_preserves_other_loads_and_polarity() {
    let (net, proof) = qualify(TAIL, "rst", Polarity::Low, Limits::default()).unwrap();
    assert_eq!(proof.active, Polarity::Low);
    assert_eq!(proof.guard, None);
    let m = &net.module;
    let mut count = 0;
    for c in &m.cells {
        if let CellKind::Dff {
            q,
            d,
            en,
            ref reset,
            ..
        } = c.kind
        {
            count += 1;
            assert_eq!(d, m.ports[3].signal);
            if m.signals.iter().find(|s| s.id == q).unwrap().name == "a" {
                let r = reset.as_ref().unwrap();
                assert_eq!(
                    (r.kind, r.active, r.value.as_str()),
                    (ResetKind::Sync, Polarity::Low, "1")
                );
                assert_eq!(en, Some(m.ports[2].signal));
            } else {
                assert!(reset.is_none() && en.is_none());
            }
        }
    }
    assert_eq!(count, 2);
    let (bits, _) = passes::bitblast(&net).unwrap();
    let (plain, stats) = passes::sequential::lower_sync_controls(&bits, Limits::default()).unwrap();
    assert_eq!(stats.observables, 3);
    assert!(plain.module.cells.iter().all(|c| !matches!(
        c.kind,
        ir::BitCellKind::Dff { reset: Some(_), .. } | ir::BitCellKind::Dff { en: Some(_), .. }
    )));
}

#[test]
fn guarded_data_is_discharged_only_when_it_cannot_leak() {
    let safe = "reg valid=0,payload=1; assign y=valid & payload;
        always @(posedge clk) if(rst) valid<=0; else begin
            valid<=en; if(en) payload<=d; end";
    let (_, proof) = qualify(safe, "rst", Polarity::High, Limits::default()).unwrap();
    assert_eq!(proof.guard.as_deref(), Some("valid"));
    assert_eq!(proof.attempts, 2);
    // A reset-only comparison would miss a stale payload becoming observable later.
    let stale = safe.replace("if(en) payload", "if(!en) payload");
    let err = qualify(&stale, "rst", Polarity::High, Limits::default()).unwrap_err();
    assert_eq!(err.code, "E_EQUIV");
    assert!(err.message.contains("Step replayed"));
    // Even an output selected only after reset is part of the observation.
    let exposed = safe.replace("valid & payload", "!rst & payload");
    let err = qualify(&exposed, "rst", Polarity::High, Limits::default()).unwrap_err();
    assert_eq!(err.code, "E_EQUIV");
    assert!(err.message.contains("post-reset output mismatch"));
}

#[test]
fn qualification_rejects_wrong_assumptions_and_inconclusive_search() {
    for port in ["missing", "clk", "en", "rst", "y"] {
        let err = qualify(TAIL, port, Polarity::High, Limits::default()).unwrap_err();
        assert_eq!(err.code, "E_RESET");
    }
    for body in [
        "reg q=1; assign y=q; always @(negedge clk) if(rst) q<=0; else q<=d;",
        "reg q=1; assign y=q; always @(posedge clk or posedge rst) if(rst) q<=0; else q<=d;",
        "reg q=1,b=1; assign y=q^b; always @(posedge clk) if(rst) q<=0; else q<=d; always @(posedge en) if(rst) b<=0; else b<=d;",
        "reg q=1; assign y=q; always @(posedge clk) begin if(rst) q<=0; if(en) q<=d; end",
    ] {
        assert_eq!(qualify(body,"rst",Polarity::High,Limits::default()).unwrap_err().code,"E_RESET", "{body}");
    }
    let tiny = Limits {
        max_decisions: 0,
        ..Limits::default()
    };
    assert_eq!(
        qualify(TAIL, "rst", Polarity::Low, tiny).unwrap_err().code,
        "E_LIMIT"
    );
}

#![cfg(feature = "slang")]
use ir::Polarity;
use passes::equiv::sat::Limits;
use rtl_ir::ValidatedDesign;
use rtl_lower::{lower, lower_with_case_reset};

const SOURCE: &str = include_str!("../../../benchmarks/r31/replicated_decode.sv");

fn design(src: &str) -> ValidatedDesign {
    slang_frontend::typed_rtl("copy.sv", src, "replicated_decode")
        .unwrap()
        .finish()
        .unwrap()
}

#[test]
fn induction_requires_startup_and_preserves_both_copies() {
    for (src, level) in [
        (SOURCE.to_owned(), Polarity::Low),
        // With complementary labels from two copies, equality is needed
        // for coverage as well as exclusion.
        (
            SOURCE
                .replace("unique case", "priority case")
                .replace("default:   y = 0;", ""),
            Polarity::Low,
        ),
        (
            SOURCE
                .replace("negedge rst_n", "posedge rst_n")
                .replace("!rst_n", "rst_n"),
            Polarity::High,
        ),
        (
            SOURCE.replace(
                "else if (load) valid <= 1;",
                "else valid <= load | (valid & opcode);",
            ),
            Polarity::Low,
        ),
        (SOURCE.replace("if (load) begin", "begin"), Polarity::Low),
    ] {
        let d = design(&src);
        assert_eq!(lower(&d).unwrap_err().code, "E_UNSUPPORTED");
        let hw = lower_with_case_reset(&d, "rst_n", level, Limits::default()).unwrap();
        assert_eq!(hw.case_invariants.len(), 1);
        let inv = &hw.case_invariants[0];
        assert_eq!(level, inv.active);
        assert_ne!(inv.left, inv.right);
        assert_eq!(inv.span.line, 15);
        let qs: Vec<_> = hw
            .net
            .module
            .cells
            .iter()
            .filter_map(|c| match c.kind {
                ir::CellKind::Dff { q, .. } => Some(q),
                _ => None,
            })
            .collect();
        assert_eq!(qs.len(), 3);
        assert!(qs.contains(&inv.left) && qs.contains(&inv.right) && qs.contains(&inv.valid));
        assert_eq!(lower(&d).unwrap_err().code, "E_UNSUPPORTED");
    }
}

#[test]
fn failed_base_step_or_path_cannot_authorize_equality() {
    for (before, after) in [
        ("valid <= 0", "valid <= 1"),
        ("if (load) valid", "if (opcode) valid"),
        ("if (load) begin", "if (opcode) begin"),
        ("instr_alu <= opcode", "instr_alu <= ~opcode"),
        ("if (valid) begin", "if (valid || load) begin"),
        ("if (valid) begin", "if (!valid) begin"),
        ("!instr:", "instr:"),
        ("@(posedge clk)\n", "@(negedge clk)\n"),
        ("instr_alu <= opcode;", "if (opcode) instr_alu <= opcode;"),
    ] {
        let src = SOURCE.replace(before, after);
        assert_ne!(src, SOURCE);
        let err = lower_with_case_reset(&design(&src), "rst_n", Polarity::Low, Limits::default())
            .unwrap_err();
        assert_eq!(err.code, "E_UNSUPPORTED", "{after}: {err}");
        assert!(err.message.contains("overlapping"), "{err}");
    }
}

#[test]
fn bad_reset_and_proof_limits_fail_closed() {
    let d = design(SOURCE);
    for (pin, level) in [
        ("missing", Polarity::Low),
        ("rst_n", Polarity::High),
        ("clk", Polarity::High),
    ] {
        assert_eq!(
            lower_with_case_reset(&d, pin, level, Limits::default())
                .unwrap_err()
                .code,
            "E_RESET"
        );
    }
    let err = lower_with_case_reset(
        &d,
        "rst_n",
        Polarity::Low,
        Limits {
            max_decisions: 0,
            ..Limits::default()
        },
    )
    .unwrap_err();
    assert_eq!(err.code, "E_LIMIT");
    assert_eq!(err.span.unwrap().line, 15);
}

#[test]
fn replicated_registers_may_share_the_startup_reset() {
    let source = SOURCE.replace(
        "always_ff @(posedge clk)\n        if (load) begin",
        "always_ff @(posedge clk or negedge rst_n)
            if (!rst_n) begin
                instr <= 0;
                instr_alu <= 0;
            end else if (load) begin",
    );
    let d = design(&source);
    assert_eq!(lower(&d).unwrap_err().code, "E_UNSUPPORTED");
    let hw = lower_with_case_reset(&d, "rst_n", Polarity::Low, Limits::default()).unwrap();
    assert_eq!(hw.case_invariants.len(), 1);
    assert_eq!(
        hw.net
            .module
            .cells
            .iter()
            .filter(|c| matches!(c.kind, ir::CellKind::Dff { reset: Some(_), .. }))
            .count(),
        3
    );

    for bad in [
        source.replace("instr_alu <= 0;", "instr_alu <= 1;"),
        source.replace("instr_alu <= opcode;", "instr_alu <= ~opcode;"),
        source.replace("if (valid) begin", "if (load) begin"),
    ] {
        let err = lower_with_case_reset(&design(&bad), "rst_n", Polarity::Low, Limits::default())
            .unwrap_err();
        assert_eq!(err.code, "E_UNSUPPORTED");
        assert!(err.message.contains("overlapping"), "{err}");
    }
}

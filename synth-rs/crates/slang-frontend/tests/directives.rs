#![cfg(feature = "slang")]
use slang_frontend::{project, Options};

const GUARD: &str = include_str!("../../../benchmarks/r31/guard.sv");

#[test]
fn controller_guard_depends_on_actual_macro_state() {
    let sources = [("guard.sv", GUARD)];
    project(
        &sources,
        "guard",
        &Options {
            defines: vec!["SYNTHESIS=0"],
            ..Default::default()
        },
    )
    .unwrap()
    .finish()
    .unwrap();
    let error = project(&sources, "guard", &Options::default())
        .err()
        .unwrap();
    assert_eq!(error.code, "E_UNSUPPORTED");
    assert_eq!(error.span.unwrap().line, 3);
}

#[test]
fn definitions_follow_compilation_unit_boundaries() {
    let sources = [("defs.sv", "`define SYNTHESIS\n"), ("guard.sv", GUARD)];
    project(
        &sources,
        "guard",
        &Options {
            single_unit: true,
            ..Default::default()
        },
    )
    .unwrap()
    .finish()
    .unwrap();
    let error = project(&sources, "guard", &Options::default())
        .err()
        .unwrap();
    assert_eq!(error.span.unwrap().file.as_ref(), "guard.sv");
}

#[test]
fn nested_skips_do_not_hide_active_guarded_drivers() {
    let source = r#"`define KEEP
module m(input a, output y);
`ifdef NEVER
`ifndef NESTED
// synopsys translate_off
assign y = 0;
// synopsys translate_on
`endif
`elsif KEEP
assign y = a;
`else
// synthesis translate_off
assign y = ~a;
// synthesis translate_on
`endif
endmodule
"#;
    for settled in [false, true] {
        let options = Options {
            settled,
            ..Default::default()
        };
        project(&[("m.sv", source)], "m", &options)
            .unwrap()
            .finish()
            .unwrap();
        let active = source
            .replace("`define KEEP", "`define KEEP\n`undef KEEP")
            .replace('\n', "\r\n");
        let error = project(&[("m.sv", &active)], "m", &options).err().unwrap();
        assert_eq!(error.code, "E_UNSUPPORTED");
        let span = error.span.unwrap();
        assert_eq!(span.line, 14);
        assert_eq!(span.start as usize, active.find("assign y = ~a;").unwrap());
    }
}

#[test]
fn active_directives_after_inactive_code_are_checked() {
    let source = GUARD.replace(
        "    assign y = a;",
        "    assign y = a; // synthesis full_case",
    );
    let options = Options {
        defines: vec!["SYNTHESIS"],
        ..Default::default()
    };
    let error = project(&[("guard.sv", &source)], "guard", &options)
        .err()
        .unwrap();
    assert_eq!(error.span.unwrap().line, 7);
}

#[test]
fn included_definitions_control_direct_buffers() {
    let tmp = std::env::temp_dir().join(format!("synth-rs-guard-{}", std::process::id()));
    std::fs::create_dir_all(&tmp).unwrap();
    let header = tmp.join("guard_config.svh");
    std::fs::write(&header, "`define SYNTHESIS\n").unwrap();
    let source = format!("`include \"guard_config.svh\"\n{GUARD}");
    let options = Options {
        includes: vec![tmp.to_str().unwrap()],
        ..Default::default()
    };
    let result = project(&[("guard.sv", &source)], "guard", &options);
    std::fs::remove_file(header).unwrap();
    std::fs::remove_dir(tmp).unwrap();
    result.unwrap().finish().unwrap();
}

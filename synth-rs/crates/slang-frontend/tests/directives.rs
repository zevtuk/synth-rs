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

fn guard(body: &str) -> String {
    format!("module m(input clk,a,output y);\n// pragma translate_off\n{body}\n// pragma translate_on\nassign y=a; endmodule")
}

#[test]
fn diagnostic_members_and_preprocessor_state() {
    for body in [
        "initial begin assert(a); assert(a > 0) else $error(\"bad\"); end",
        "assert property (@(posedge clk) a |=> $stable(a));",
        "initial begin assert(a); end\ninitial begin assert(a); end",
    ] {
        let src = guard(body).replace('\n', "\r\n");
        project(&[("m.sv", &src)], "m", &Options::default())
            .unwrap_or_else(|e| panic!("{body}: {e}"))
            .finish()
            .unwrap();
    }
    let src = guard("`ifndef VERILATOR\nassign y=~a;\n`endif");
    let opt = Options {
        defines: vec!["VERILATOR"],
        ..Options::default()
    };
    project(&[("m.sv", &src)], "m", &opt)
        .unwrap()
        .finish()
        .unwrap();
    assert!(project(&[("m.sv", &src)], "m", &Options::default()).is_err());
}

#[test]
fn reject_hidden_effects_and_ambiguous_boundaries() {
    for body in [
        "initial begin assert(a); y=0; end",
        "initial begin assert(a) else y=0; end",
        "initial begin assert(a); end assign y=0;",
        "initial begin assert(a); end\nassign y=0;",
        "initial begin assert(a++) else $error(\"bad\"); end",
        "initial begin assert(a) else $error(\"bad\", a++); end",
        "initial begin assert(f()); end",
        "initial begin assert(f); end",
        "initial begin assert(a) else f; end",
        "initial begin assert(a) else `REPORT(\"bad\"); end",
        "initial begin assert(a); end\n`define BAD",
        "initial begin assert(a); end\n// pragma translate_off",
        "initial begin assert(a); end\n// synthesis translate_on",
        "`ifndef VERILATOR\ninitial begin assert(a); end\n`else\nassign y=0;\n`endif",
    ] {
        let src = guard(body).replace(
            "// pragma translate_off",
            "function automatic bit f(); return a; endfunction\n// pragma translate_off",
        );
        let src = format!("`define REPORT(msg) $error(msg)\n{src}");
        let err = project(&[("m.sv", &src)], "m", &Options::default())
            .err()
            .unwrap_or_else(|| panic!("{body}"));
        assert_eq!(err.code, "E_UNSUPPORTED", "{body}");
        assert_eq!(err.span.unwrap().line, 4, "{body}");
    }
}

#[test]
fn unknown_return_requires_a_unique_uncalled_package_function() {
    let pkg="package p; function automatic logic [1:0] spare(input bit v); return 2'bxz; endfunction endpackage";
    let top = "module m(input bit a, output logic [1:0] y); assign y={a,a}; endmodule";
    let import =
        |pkg: &str, top: &str| project(&[("p.sv", pkg), ("m.sv", top)], "m", &Options::default());
    import(pkg, top).unwrap().finish().unwrap();
    for expr in [
        "p::spare(a)",
        "p::spare(1'b0) & 2'b00",
        "`CALL(a)",
        "p::\\spare (a)",
        "2'b0x",
        "2'bz0",
    ] {
        let src = format!(
            "`define CALL(x) p::spare(x)\n{}",
            top.replace("{a,a}", expr)
        );
        let err = import(pkg, &src).err().unwrap_or_else(|| panic!("{expr}"));
        assert_eq!(err.code, "E_UNSUPPORTED", "{expr}: {err}");
        assert!(err.message.contains("four-state literal"), "{expr}: {err}");
    }
    for other in [
        pkg.replace("automatic", "static"),
        pkg.replace("return 2'bxz", "return 2'bxz & 2'b00"),
    ] {
        assert!(import(&other, top).is_err());
    }
}

#[test]
fn member_removal_cannot_capture_the_next_generate_item() {
    let src = guard("initial begin assert(a); end")
        .replace("// pragma translate_off", "if (0)\n// pragma translate_off");
    assert!(project(&[("m.sv", &src)], "m", &Options::default()).is_err());
}

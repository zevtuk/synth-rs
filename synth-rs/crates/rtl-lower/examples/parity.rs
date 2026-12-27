//! Regression driver. Run via benchmarks/r0/parity.py.
use ir::{Polarity, WordNetlist};
use passes::equiv::{compare_lowerings, sat::Limits};
use std::{error::Error, fs};
type Result<T> = std::result::Result<T, Box<dyn Error>>;
fn main() {
    if let Err(e) = run() {
        eprintln!("{e}");
        std::process::exit(1)
    }
}
fn lower(design: rtl_ir::Design, reset: bool) -> Result<WordNetlist> {
    let d = design.finish()?;
    let hw = if reset {
        let (hw, proof) =
            rtl_lower::lower_with_reset(&d, "rst", Polarity::High, Limits::default())?;
        println!(
            "first rising edge rst={:?}, base/observation/step UNSAT",
            proof.active
        );
        hw
    } else {
        rtl_lower::lower(&d)?
    };
    Ok(hw.net)
}
fn emit_pair(label: &str, net: &WordNetlist) -> Result<()> {
    let (bits, _) = passes::bitblast(net)?;
    fs::write(format!("{label}.sv"), emit::emit_verilog(net)?)?;
    fs::write(format!("{label}_bits.sv"), emit::emit_bit_verilog(&bits)?)?;
    Ok(())
}
fn run() -> Result<()> {
    let mut args = std::env::args().skip(1);
    let top = args.next().ok_or("expected top")?;
    let reset = args.next().as_deref() == Some("reset");
    let limits = Limits::default();
    let src = fs::read_to_string("input.sv")?;
    #[cfg(feature = "slang")]
    if args.next().as_deref() == Some("slang-only") {
        let net = lower(slang_frontend::typed_rtl("input.sv", &src, &top)?, reset)?;
        return emit_pair("slang", &net);
    }
    let ast = sv_frontend::parse_file("input.sv", &src)?;
    let design = elaborate::typed_rtl(&ast, &top, &[("input.sv", &src)])?;
    let hw = lower(design, reset)?;
    let direct = if reset {
        elaborate::elaborate_with_reset(&ast, &top, "rst", Polarity::High, limits)?.0
    } else {
        elaborate::elaborate_top(&ast, &top)?
    };
    let n = compare_lowerings(&direct, &hw, limits)?;
    println!("{top} native UNSAT state={n}");
    #[cfg(feature = "slang")]
    {
        let other = lower(slang_frontend::typed_rtl("input.sv", &src, &top)?, reset)?;
        let n = compare_lowerings(&hw, &other, limits)?;
        println!("{top} slang UNSAT state={n}");
        emit_pair("slang", &other)?;
    }
    emit_pair("native", &hw)
}

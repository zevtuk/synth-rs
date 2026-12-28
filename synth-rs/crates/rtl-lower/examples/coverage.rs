//! Stage trace for benchmarks/r12. Keep the normal parity transcript unchanged.
use ir::Polarity;
use passes::equiv::sat::Limits;
use std::{error::Error, fs};

fn main() {
    if let Err(err) = probe() {
        eprintln!("{err}");
        std::process::exit(1);
    }
}

fn probe() -> Result<(), Box<dyn Error>> {
    let mut args = std::env::args().skip(1);
    let frontend = args.next().ok_or("missing frontend")?;
    let top = args.next().ok_or("missing top")?;
    let reset = args.next().as_deref() == Some("reset");
    let src = fs::read_to_string("input.sv")?;
    println!("elaboration");
    let design = match frontend.as_str() {
        "native" => {
            let ast = sv_frontend::parse_file("input.sv", &src)?;
            elaborate::typed_rtl(&ast, &top, &[("input.sv", &src)])?
        }
        #[cfg(feature = "slang")]
        "slang" => {
            // E_SLANG denotes compiler diagnostics. The adapter exports all
            // other source rejections after elaboration, during import.
            let result = slang_frontend::typed_rtl("input.sv", &src, &top);
            if !matches!(&result, Err(e) if e.code == "E_SLANG") {
                println!("import");
            }
            result?
        }
        _ => return Err("frontend unavailable".into()),
    };
    println!("validation");
    let design = design.finish()?;
    println!("lowering");
    if reset {
        let result = rtl_lower::lower_with_reset(&design, "rst", Polarity::High, Limits::default());
        if matches!(&result, Err(e) if e.code == "E_EQUIV") {
            println!("proof");
        }
        result?;
    } else {
        rtl_lower::lower(&design)?;
    }
    Ok(())
}

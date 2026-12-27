//! Print a validated Typed RTL snapshot without invoking word lowering.
use std::{env, error::Error, fs};

fn main() -> Result<(), Box<dyn Error>> {
    let mut args = env::args().skip(1);
    let top = args
        .next()
        .ok_or("usage: typed_rtl TOP FILE.sv [FILE.sv ...]")?;
    let design = {
        let files = args
            .map(|name| {
                let text = fs::read_to_string(&name)?;
                Ok((name, text))
            })
            .collect::<std::io::Result<Vec<_>>>()?;
        let sources = files
            .iter()
            .map(|(path, text)| (path.as_str(), text.as_str()))
            .collect::<Vec<_>>();
        let mut inputs = sources.iter();
        let &(name, text) = inputs.next().ok_or("expected a source file")?;
        let mut ast = sv_frontend::parse_file(name, text)?;
        for &(name, text) in inputs {
            ast.items.extend(sv_frontend::parse_file(name, text)?.items);
        }
        elaborate::typed_rtl(&ast, &top, &sources)?
    };
    print!("{}", design.finish()?);
    Ok(())
}

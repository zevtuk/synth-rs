//! Emit reproducible source-to-port records followed by their typed bindings.
#[cfg(feature = "slang")]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    for (top, path) in [
        ("channels", "benchmarks/r20/channels.sv"),
        ("wiring", "benchmarks/r21/wiring.sv"),
    ] {
        let text = std::fs::read_to_string(path)?;
        let design = slang_frontend::typed_rtl(path, &text, top)?.finish()?;
        let d = design.design();
        let mut todo = vec![(design.top(), top.to_owned())];
        while let Some((id, name)) = todo.pop() {
            let inst = d.instance(id)?;
            for port in &inst.ports {
                let sig = d.signal(port.signal)?;
                let span = d.span(sig.span)?;
                println!(
                    "{}.{}, {:?}, {}, {}:{}:{}",
                    name, port.name, port.direction, port.signal, span.file, span.line, span.column
                );
            }
            for child in inst.children.iter().rev() {
                todo.push((*child, format!("{}.{}", name, d.instance(*child)?.name)));
            }
        }
        print!("{}", design.dump());
    }
    Ok(())
}

#[cfg(not(feature = "slang"))]
fn main() {
    eprintln!("requires --features slang");
    std::process::exit(1)
}

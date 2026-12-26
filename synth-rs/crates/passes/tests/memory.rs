use passes::bitblast;
const SRC: &str = include_str!("../../../examples/memory.sv");

fn lower(text: &str) -> Result<ir::WordNetlist, elaborate::ElaborateError> {
    let file = sv_frontend::parse_file("memory.sv", text).unwrap();
    elaborate::elaborate(&file)
}

#[test]
fn memory_width_and_depth_boundaries() {
    for (aw, w) in [(1, 1), (2, 4), (3, 8), (4, 3), (5, 32)] {
        let src = SRC
            .replace("AW=3", &format!("AW={aw}"))
            .replace("W=8", &format!("W={w}"));
        let word = lower(&src).unwrap();
        let mem = word.module.memory.as_ref().unwrap();
        assert_eq!(mem.entries.len(), 1 << aw);
        let (_, s) = bitblast(&word).unwrap();
        assert_eq!(s.registers, ((1 << aw) + 1) * w);
        println!(
            "memory {}x{w} registers={} proof={} decisions={}",
            1 << aw,
            s.registers,
            s.proof,
            s.proof_stats.search.decisions
        );
    }
}

#[test]
fn detect_bad_addresses_and_collision_bypass() {
    let word = lower(SRC).unwrap();
    let mem = word.module.memory.as_ref().unwrap();
    let mut invalid = word.clone();
    invalid.module.memory.as_mut().unwrap().entries[0] = mem.entries[1];
    assert_eq!(invalid.validate().unwrap_err().code, "E_MEMORY");
    for read in [true, false] {
        let mut bad = word.clone();
        for c in &mut bad.module.cells {
            if let ir::CellKind::Dff { q, d, en, .. } = &mut c.kind {
                if read && *q == mem.read_data {
                    *d = mem.write_data;
                }
                if !read && *q == mem.entries[0] {
                    *en = Some(mem.write_enable);
                }
            }
        }
        bad.validate().unwrap();
        assert_eq!(bitblast(&bad).unwrap_err().code, "E_EQUIV");
    }
}

#[test]
fn reject_unsupported_memory_forms() {
    for (from, to) in [
        ("AW=3", "AW=6"),
        ("W=8", "W=33"),
        ("0:(1<<AW)-1", "0:6"),
        ("0:(1<<AW)-1", "1:8"),
        ("0:(1<<AW)-1", "0:3"),
        ("posedge", "negedge"),
        ("mem[wa] <= wd", "mem[wa] = wd"),
        ("mem[ra]", "mem[ra+1]"),
        ("if (we)", "if (we) mem[wa] <= wd; if (we)"),
        ("rd <=", "if(we) rd <= 0; else rd <="),
        ("logic [W-1:0] mem", "logic signed [W-1:0] mem"),
    ] {
        let src = SRC.replace(from, to);
        let err = lower(&src).unwrap_err();
        assert_eq!(err.code, "E_MEMORY", "{src}");
    }
}

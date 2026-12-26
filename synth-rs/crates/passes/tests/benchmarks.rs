//! Small, independently measurable M5 cones. The CLI harness also
//! simulates their combination in examples/aig_bench.sv.
use passes::{
    aig,
    aig::{balance, require_aig_equivalent, rewrite, simulate, sweep},
    bitblast, const_prop, dce,
    equiv::sat::Limits,
    hashing, ProofStatus,
};

#[test]
fn small_cones_against_exhaustive_reference() {
    let lib = techlib::parse_liberty(
        "educational.lib",
        include_str!("../../../examples/techlib/educational.lib"),
    )
    .unwrap();
    for (tag, width, expression) in [
        ("adder", 5, "{1'b0,a}+{1'b0,b}"),
        ("comparator", 1, "a<b"),
        (
            "mux_tree",
            1,
            "b[1] ? (b[0] ? a[3] : a[2]) : (b[0] ? a[1] : a[0])",
        ),
        ("redundant", 1, "(a[0]&b[0])|(a[0]&b[1])|(a[0]&b[2])"),
        ("chain", 1, "a[0]&a[1]&a[2]&a[3]&b[0]&b[1]&b[2]&b[3]"),
    ] {
        let source = format!(
            "module m(input [3:0] a,b,output [{}:0] y); assign y={expression}; endmodule",
            width - 1
        );
        let ast = sv_frontend::parse_file("bench.sv", &source).unwrap();
        let word = elaborate::elaborate(&ast).unwrap();
        let raw = bitblast(&word).unwrap().0;
        let bits = hashing(&dce(&const_prop(&raw).unwrap().0).unwrap().0)
            .unwrap()
            .0;
        let (g, l) = aig(&bits).unwrap();
        let (b, bs) = balance(&g).unwrap();
        let (r, rs) = rewrite(&b).unwrap();
        let (s, ss) = sweep(&r).unwrap();
        require_aig_equivalent(&raw, &s, Limits::default()).unwrap();
        assert_eq!(
            [l.proof, bs.proof, rs.proof, ss.proof],
            [ProofStatus::Equivalent; 4]
        );
        let stages = [l.after, bs.after, rs.after, ss.after].map(|m| (m.ands, m.depth));
        println!("benchmark {tag} (ANDs, depth) {stages:?} 256 vectors, 5 UNSAT");
        let mapped = [&g, &b, &r, &s].map(|graph| {
            let (net, stats) = passes::techmap(&raw, graph, &lib).unwrap();
            assert_eq!(stats.proof, ProofStatus::Equivalent);
            assert_eq!(stats.proof_stats.observables, width);
            assert_eq!(
                stats.area,
                techlib::validate_mapped(&net, &lib).unwrap().area
            );
            (stats.instances, stats.area, stats.pruned)
        });
        println!("mapped {tag} (instances, area, pruned) {mapped:?} 8 UNSAT");
        match tag {
            "redundant" => assert!(ss.after.ands < l.after.ands),
            "chain" => assert!(ss.after.depth < l.after.depth),
            _ => {}
        }
        for v in 0..256usize {
            let (a, x) = (v & 15, v >> 4);
            let value = match tag {
                "adder" => a + x,
                "comparator" => usize::from(a < x),
                "mux_tree" => (a >> (x & 3)) & 1,
                "redundant" => (a & 1) & usize::from(x & 7 != 0),
                "chain" => usize::from(v == 255),
                _ => unreachable!(),
            };
            let bits = |value: usize, width| {
                (0..width)
                    .map(|i| value & (1 << i) != 0)
                    .collect::<Vec<_>>()
            };
            let inputs = bits(v, 8);
            let expected = bits(value, width);
            for graph in [&g, &b, &r, &s] {
                assert_eq!(simulate(graph, &inputs).unwrap(), expected, "{tag} {v}");
            }
        }
    }
}

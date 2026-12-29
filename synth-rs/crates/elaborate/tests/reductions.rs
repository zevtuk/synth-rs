use elaborate::{elaborate, elaborate_with_reduction, Reduction};
use passes::aig::simulate;

fn check(n: usize, width: usize, exhaustive: bool) {
    let src = format!(
        "module m(input [{}:0] a, input [{}:0] seed, output logic [{}:0] y);
         always_comb begin
             y = seed;
             for (int i=0; i<{n}; i++) y += a[i];
         end endmodule",
        n - 1,
        width - 1,
        width - 1
    );
    let ast = sv_frontend::parse(&src).unwrap();
    let balanced = elaborate(&ast).unwrap();
    assert_eq!(
        balanced,
        elaborate_with_reduction(&ast, "m", Reduction::Balanced).unwrap()
    );
    let mask = (1usize << width) - 1;
    for mode in [Reduction::Csa31, Reduction::Csa63] {
        let net = elaborate_with_reduction(&ast, "m", mode).unwrap();
        if n >= 3 {
            assert_ne!(net, balanced);
        }
        let bits = passes::bitblast(&net).unwrap().0;
        let graph = passes::aig(&bits).unwrap().0;
        let cases = if exhaustive { 1 << (n + width) } else { n + 1 };
        for case in 0..cases {
            let seed = if exhaustive { case >> n } else { mask };
            let mut inputs: Vec<_> = (0..n)
                .map(|i| {
                    if exhaustive {
                        case >> i & 1 != 0
                    } else {
                        i < case
                    }
                })
                .collect();
            let count = inputs.iter().filter(|&&x| x).count();
            inputs.extend((0..width).map(|i| seed >> i & 1 != 0));
            let result = simulate(&graph, &inputs)
                .unwrap()
                .iter()
                .rev()
                .fold(0, |a, &b| 2 * a + usize::from(b));
            assert_eq!(
                result,
                (seed + count) & mask,
                "{mode:?} n={n} width={width} case={case}"
            );
        }
    }
}

#[test]
fn exhaustive_seed_and_overflow() {
    for n in 2..=7 {
        for width in 1..=3 {
            check(n, width, true);
        }
    }
}

#[test]
fn group_boundaries_and_partial_tails() {
    for n in [30, 31, 32, 33, 62, 63, 64, 65, 94] {
        check(n, 8, false);
        check(n, 3, false);
    }
}

//! Exact local matching and verified technology mapping (IR_SPEC §7.4).
mod cache;
pub use cache::CoverCache;
mod cover;
mod load;
mod materialize;
mod recovery;
mod sequential;
mod timing;
pub use timing::{TimingGoal, TimingSearch};
mod verify;
use crate::aig::{Cut, MAX_CUT_SIZE};
pub use cover::{cover_aig, cover_aig_with_limits};
use ir::{IrError, Literal};
pub use materialize::CombinationalCover;
pub use sequential::{techmap, TechMapPass, TechMapStats};
use std::collections::BTreeMap;
use techlib::{CellModel, TechLibrary};
pub use verify::require_mapped_equivalent;

/// The named cell output, XOR output_inverted, realizes the cut function.
/// Inverted literals are polarity requirements for the cover, never free gates.
#[derive(Debug, Clone, PartialEq)]
pub struct CellMatch<'a> {
    pub cell: &'a CellModel,
    pub output: &'a str,
    pub output_inverted: bool,
    /// Named input bindings in library declaration order.
    pub inputs: Vec<(&'a str, Literal)>,
}

struct Pattern<'a> {
    cell: &'a CellModel,
    output: &'a str,
    output_inverted: bool,
    /// For each input pin, its leaf position and required polarity.
    binding: Vec<(usize, bool)>,
}

/// Compile once per library. The key includes arity because leading zero rows
/// (and even all-zero tables) are significant.
pub struct CutMatcher<'a> {
    patterns: BTreeMap<(usize, u16), Vec<Pattern<'a>>>,
}

impl<'a> CutMatcher<'a> {
    pub fn new(lib: &'a TechLibrary) -> Result<Self, IrError> {
        lib.validate()?;
        let mut index = Self {
            patterns: BTreeMap::new(),
        };
        for cell in &lib.cells {
            let n = cell.input_pins.len();
            if cell.ff.is_some() || n > MAX_CUT_SIZE {
                continue;
            }
            for output in &cell.output_pins {
                let table = output
                    .function
                    .as_ref()
                    .expect("validated combinational output")
                    .as_bytes();
                permutations(n, &mut Vec::new(), &mut |order| {
                    for phase in 0..1usize << n {
                        let mut truth = 0u16;
                        for row in 0..1usize << n {
                            let mut pin_row = phase;
                            for (pin, &leaf) in order.iter().enumerate() {
                                pin_row ^= ((row >> leaf) & 1) << pin;
                            }
                            if table[pin_row] == b'1' {
                                truth |= 1 << row;
                            }
                        }
                        for output_inverted in [false, true] {
                            let key = if output_inverted {
                                truth ^ mask(n)
                            } else {
                                truth
                            };
                            index.patterns.entry((n, key)).or_default().push(Pattern {
                                cell,
                                output: &output.name,
                                output_inverted,
                                binding: order
                                    .iter()
                                    .enumerate()
                                    .map(|(pin, &leaf)| (leaf, phase & (1 << pin) != 0))
                                    .collect(),
                            });
                        }
                    }
                });
            }
        }
        Ok(index)
    }

    /// Accept cuts from enumerate_cuts, including the empty constant and unit
    /// cuts. A well-formed cut with no implementing cell returns an empty list.
    pub fn match_cut(&self, cut: &Cut) -> Result<Vec<CellMatch<'a>>, IrError> {
        let n = cut.leaves.len();
        if n > MAX_CUT_SIZE
            || cut.truth & !mask(n) != 0
            || cut.leaves.first().is_some_and(|id| id.0 == 0)
            || cut.leaves.windows(2).any(|w| w[0] >= w[1])
        {
            return Err(IrError {
                layer: "mapped",
                code: "E_MAP",
                message: "invalid cut size, leaves or truth bits".into(),
                span: None,
                notes: vec![],
            });
        }
        Ok(self
            .patterns
            .get(&(n, cut.truth))
            .into_iter()
            .flatten()
            .map(|p| CellMatch {
                cell: p.cell,
                output: p.output,
                output_inverted: p.output_inverted,
                inputs: p
                    .cell
                    .input_pins
                    .iter()
                    .zip(&p.binding)
                    .map(|(pin, &(i, neg))| {
                        (
                            pin.as_str(),
                            Literal {
                                node: cut.leaves[i],
                                neg,
                            },
                        )
                    })
                    .collect(),
            })
            .collect())
    }
}

fn mask(n: usize) -> u16 {
    u16::MAX >> (16 - (1 << n))
}

fn permutations(n: usize, order: &mut Vec<usize>, visit: &mut impl FnMut(&[usize])) {
    if order.len() == n {
        visit(order);
        return;
    }
    for leaf in 0..n {
        if !order.contains(&leaf) {
            order.push(leaf);
            permutations(n, order, visit);
            order.pop();
        }
    }
}

//! Full Tseitin equivalences for combinational bit IR.
use super::{error, Cnf, Lit, Miter, Var};
use ir::{BitCellKind::*, BitError, BitId, BitNetlist, Direction};
use std::collections::BTreeMap;

/// Maps one design's bit namespace to dense formula variables.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Encoding {
    cnf: Cnf,
    variables: BTreeMap<BitId, Var>,
    sources: Vec<Var>,
}

impl Encoding {
    /// Encode all gates without constraining outputs. A sequential design
    /// must first be cut at matched registers by Boundary::miter.
    pub fn new(net: &BitNetlist) -> Result<Self, BitError> {
        net.validate()?;
        let m = &net.module;
        let mut bits: Vec<_> = m.bits.iter().map(|b| b.id).collect();
        bits.sort_unstable();
        let variables: BTreeMap<_, _> = bits
            .into_iter()
            .enumerate()
            .map(|(i, id)| (id, Var(i)))
            .collect();
        let sources = m
            .ports
            .iter()
            .filter(|p| p.direction == Direction::Input)
            .flat_map(|p| p.bits.iter().map(|id| variables[id]))
            .collect();
        let mut cnf = Cnf::new(variables.len());
        let lit = |id| variables[&id].positive();
        for c in &m.cells {
            let y = lit(c.kind.output());
            match c.kind {
                Const0 { .. } => cnf.push([!y]),
                Const1 { .. } => cnf.push([y]),
                Buf { a, .. } => equal(&mut cnf, y, lit(a)),
                Not { a, .. } => equal(&mut cnf, y, !lit(a)),
                And2 { a, b, .. } => and(&mut cnf, y, lit(a), lit(b)),
                Nand2 { a, b, .. } => and(&mut cnf, !y, lit(a), lit(b)),
                // De Morgan lets OR and NOR reuse the AND relation.
                Or2 { a, b, .. } => and(&mut cnf, !y, !lit(a), !lit(b)),
                Nor2 { a, b, .. } => and(&mut cnf, y, !lit(a), !lit(b)),
                Xor2 { a, b, .. } => xor(&mut cnf, y, lit(a), lit(b)),
                Xnor2 { a, b, .. } => xor(&mut cnf, !y, lit(a), lit(b)),
                Mux2 { sel, t, f, .. } => {
                    let (s, t, f) = (lit(sel), lit(t), lit(f));
                    // s implies y == t, !s implies y == f.
                    cnf.push([!s, !t, y]);
                    cnf.push([!s, t, !y]);
                    cnf.push([s, !f, y]);
                    cnf.push([s, f, !y]);
                }
                Dff { .. } => {
                    return Err(error(format!(
                        "DFF {} requires a register cut before CNF encoding",
                        c.id.0
                    )))
                }
            }
        }
        Ok(Self {
            cnf,
            variables,
            sources,
        })
    }

    pub fn cnf(&self) -> &Cnf {
        &self.cnf
    }

    pub fn variable(&self, id: BitId) -> Option<Var> {
        self.variables.get(&id).copied()
    }

    /// Input port order, LSB first. For a miter this is Boundary::sources().
    pub fn sources(&self) -> &[Var] {
        &self.sources
    }

    /// Project a satisfying model onto the inputs for independent replay.
    pub fn source_assignment(&self, model: &[bool]) -> Result<Vec<bool>, BitError> {
        if !self.cnf.is_satisfied_by(model)? {
            return Err(error("model does not satisfy the CNF"));
        }
        Ok(self.sources.iter().map(|v| model[v.index()]).collect())
    }
}

impl Miter {
    /// Add the positive unit clause for the miter root. Every satisfying
    /// assignment must exhibit a difference, even for a constant miter.
    pub fn disagreement_cnf(&self) -> Result<Encoding, BitError> {
        let mut encoding = Encoding::new(self.netlist())?;
        let root = encoding.variables[&self.differ()].positive();
        encoding.cnf.push([root]);
        Ok(encoding)
    }
}

fn equal(cnf: &mut Cnf, y: Lit, a: Lit) {
    cnf.push([!y, a]);
    cnf.push([y, !a]);
}

fn and(cnf: &mut Cnf, y: Lit, a: Lit, b: Lit) {
    cnf.push([!y, a]);
    cnf.push([!y, b]);
    cnf.push([y, !a, !b]);
}

fn xor(cnf: &mut Cnf, y: Lit, a: Lit, b: Lit) {
    cnf.push([a, b, !y]);
    cnf.push([!a, !b, !y]);
    cnf.push([a, !b, y]);
    cnf.push([!a, b, y]);
}

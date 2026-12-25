use super::{Gates, Wires};
use ir::{BitCellKind, BitError, BitReset, CellKind};

impl Gates<'_> {
    pub(super) fn register(&mut self, w: &Wires) -> Result<(), BitError> {
        let CellKind::Dff {
            d,
            q,
            clk,
            clk_edge,
            ref reset,
            en,
        } = self.cell.kind
        else {
            unreachable!("expected word DFF")
        };
        let clk = w[&clk][0];
        let en = en.map(|id| w[&id][0]);
        let width = w[&q].len();
        for (i, (&d, &q)) in w[&d].iter().zip(&w[&q]).enumerate() {
            // Word reset literals are MSB-first. The bit groups are LSB-first.
            let reset = reset.as_ref().map(|r| BitReset {
                kind: r.kind,
                rst: w[&r.rst][0],
                active: r.active,
                value: r.value.as_bytes()[width - 1 - i] == b'1',
            });
            self.emit(BitCellKind::Dff {
                d,
                q,
                clk,
                clk_edge,
                reset,
                en,
            })?;
        }
        Ok(())
    }
}

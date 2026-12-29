//! Symbol resolution and expression analysis for the SystemVerilog subset.
//! RTL lowering produces a validated, flat word netlist.
//!
//! ```
//! use elaborate::{Scope, Type};
//! let ast = sv_frontend::parse("module m #(parameter W=4)(output [W:0] y); endmodule")?;
//! let scope = Scope::for_module(&ast, "m")?;
//! let destination = scope.lookup("y").unwrap().ty;
//! let expr = sv_frontend::parse_expr("m.sv", "4'hf + 4'd1")?;
//! let typed = scope.analyze(&expr, destination)?;
//! assert_eq!(typed.operation, Type { width: 5, signed: false });
//! assert_eq!(typed.constant.unwrap().bits(), "10000");
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
mod comb;
mod constant;
mod expr;
mod hierarchy;
mod lanes;
mod lower;
mod memory;
mod reduction;
mod sequential;
mod typed;
pub use lower::{
    elaborate, elaborate_top, elaborate_with_reduction, elaborate_with_reset, single_top,
};
pub use reduction::Reduction;
pub use typed::typed_rtl;
mod scope;
mod width;

pub use constant::{Constant, MAX_WIDTH};
pub use scope::{Scope, Symbol, SymbolKind, Truncation};
pub use width::{Conversion, PackedRange, Selection, Type, TypedExpr};

use std::fmt;
use sv_frontend::SourceSpan;

type Result<T> = std::result::Result<T, ElaborateError>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ElaborateError {
    pub code: &'static str,
    pub layer: &'static str,
    pub message: String,
    pub span: SourceSpan,
    pub notes: Vec<String>,
}

impl ElaborateError {
    pub(crate) fn at(code: &'static str, span: &SourceSpan, message: impl Into<String>) -> Self {
        Self {
            code,
            layer: "elaborate",
            message: message.into(),
            span: span.clone(),
            notes: vec![],
        }
    }
}

impl fmt::Display for ElaborateError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let s = &self.span;
        write!(
            f,
            "{}:{}:{}: {}: {}",
            s.file, s.line, s.column, self.code, self.message
        )?;
        for note in &self.notes {
            write!(f, "\nnote: {note}")?;
        }
        Ok(())
    }
}
impl std::error::Error for ElaborateError {}

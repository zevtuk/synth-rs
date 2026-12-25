//! Verilog emission placeholder (M0).
//!
//! At M0, emission is an identity passthrough of the stored source text so
//! the CLI and differential smoke harness can be exercised before real
//! synthesis exists.

/// Emit Verilog text for a design.
///
/// M0 placeholder: returns the input source unchanged.
pub fn emit_verilog(source: &str) -> String {
    source.to_string()
}

/// Emit a placeholder echo of the input text.
pub fn emit_echo(source: &str) -> String {
    format!("// M0 emit placeholder\n{}", source)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn emit_verilog_is_identity_at_m0() {
        let src = "module m; endmodule\n";
        assert_eq!(emit_verilog(src), src);
    }

    #[test]
    fn emit_echo_prefixes_placeholder_comment() {
        let out = emit_echo("module m; endmodule\n");
        assert!(out.starts_with("// M0 emit placeholder\n"));
        assert!(out.ends_with("module m; endmodule\n"));
    }
}

#![cfg(feature = "slang")]
use slang_frontend::{project, Options};

#[test]
fn reject_other_operators_and_selected_lvalues() {
    for update in ["y += 1", "y[i] -= 1'b1", "y[2:1] -= 2'd1", "y = #1 a"] {
        let src = format!(
            "module m(input logic [3:0] a, input logic [1:0] i, output logic [3:0] y);
             always @* begin y = a; {update}; end endmodule"
        );
        let error = project(&[("m.sv", &src)], "m", &Options::default())
            .err()
            .unwrap();
        assert_eq!(error.code, "E_UNSUPPORTED", "{update}: {error:?}");
    }
}

// Check sequential blocking reads, signed extension and truncation.
module subtract(input logic signed [4:0] a, input logic signed [2:0] b,
                input logic [6:0] amount, input logic en,
                output logic signed [4:0] y, output logic [3:0] z);
    always_comb begin
        y = a;
        /* verilator lint_off WIDTH */
        y -= b;
        if (en) y -= y;
        z = a[3:0];
        z -= amount;
        /* verilator lint_on WIDTH */
    end
endmodule

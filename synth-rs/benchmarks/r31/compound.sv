// Nine input bits exercise every signed operand pair and shift count.
module compound(
    input logic signed [3:0] a,
    input logic signed [2:0] b,
    input logic [1:0] amount,
    output logic signed [3:0] sum, diff, product, quotient, rem,
    output logic [3:0] mask,
    output logic signed [3:0] left, right, aleft, aright,
    output logic [2:0] narrow
);
    always_comb begin
        /* verilator lint_off WIDTH */
        sum = a;
        sum += b;
        diff = a;
        diff -= b;
        product = a;
        product *= b;
        quotient = a;
        quotient /= 4'sd3;
        rem = a;
        rem %= 4'sd3;
        mask = a;
        mask |= mask << 1;
        mask &= b;
        if (amount[0]) mask ^= a;
        narrow = b;
        narrow += a;
        /* verilator lint_on WIDTH */
        left = a;
        left <<= amount;
        right = a;
        right >>= amount;
        aleft = a;
        aleft <<<= amount;
        aright = a;
        aright >>>= amount;
    end
endmodule

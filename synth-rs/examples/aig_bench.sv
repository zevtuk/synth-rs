// Small cones with shared operands and two forms of the same function.
module aig_bench(input [3:0] a, b, input [2:0] sel,
                 output [4:0] sum, output lt, pick, all_set,
                 output distributed, factored);
    assign sum = {1'b0, a} + {1'b0, b};
    assign lt = a < b;
    wire lo, hi;
    assign lo = sel[1] ? (sel[0] ? a[3] : a[2]) : (sel[0] ? a[1] : a[0]);
    assign hi = sel[1] ? (sel[0] ? b[3] : b[2]) : (sel[0] ? b[1] : b[0]);
    assign pick = sel[2] ? hi : lo;
    assign all_set = a[0] & a[1] & a[2] & a[3] & b[0] & b[1] & b[2] & b[3];
    assign distributed = (a[0] & b[2]) | (a[0] & b[3]);
    assign factored = a[0] & (b[2] | b[3]);
endmodule

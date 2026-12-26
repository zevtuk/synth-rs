module timing(input clk, a, b, output logic q, output y);
    always_ff @(posedge clk) q <= a & b;
    assign y = !q;
endmodule

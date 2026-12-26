module timing_remap(input clk, a, b, c, output logic q);
    always_ff @(posedge clk) q <= a & b & c;
endmodule

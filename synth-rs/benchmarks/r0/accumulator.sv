module accumulator(input clk, rst_n, en, input [7:0] a, b, output logic [8:0] q);
    always_ff @(posedge clk or negedge rst_n)
        if (!rst_n) q <= '0;
        else if (en) q <= a + b;
endmodule

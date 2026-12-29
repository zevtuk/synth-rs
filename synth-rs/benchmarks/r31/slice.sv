module slice(input clk, input [1:0] en, d, output logic [1:0] q);
    for (genvar i = 0; i < 2; i++) begin : lanes
        always_ff @(posedge clk) if (en[i]) q[i] <= d[i];
    end
endmodule

// Independent write enables. Expose zero status for each half of the bank.
module masked_bank #(parameter W = 8)
    (input clk, rst_n, input [W+W-1:0] data, mask, output logic [W+W-1:0] q,
     output low_empty, high_empty);
    always_ff @(posedge clk) begin
        if (!rst_n) q <= 0;
        else q <= (q & ~mask) | (data & mask);
    end
    assign low_empty = !q[W-1:0];
    assign high_empty = !q[W+W-1:W];
endmodule

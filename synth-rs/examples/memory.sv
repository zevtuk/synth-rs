module memory #(parameter W=8, parameter AW=3)
    (input clk, we, input [AW-1:0] ra, wa, input [W-1:0] wd, output logic [W-1:0] rd);
    logic [W-1:0] mem [0:(1<<AW)-1];
    always_ff @(posedge clk) begin
        if (we) mem[wa] <= wd;
        rd <= mem[ra];
    end
endmodule

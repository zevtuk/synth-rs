// Expand four independent row registers through array element connections.
module row(input clk, en, input [7:0] d, output logic [7:0] q);
    always_ff @(posedge clk) if (en) q <= d;
endmodule

module dual(input rclk,wclk,we,input [1:0] ra,wa,input [7:0] wd,output logic [7:0] rd);
    logic [7:0] mem [0:3];
    row r0(wclk, we && wa == 2'd0, wd, mem[0]);
    row r1(wclk, we && wa == 2'd1, wd, mem[1]);
    row r2(wclk, we && wa == 2'd2, wd, mem[2]);
    row r3(wclk, we && wa == 2'd3, wd, mem[3]);
    always_ff @(posedge rclk)
        rd <= mem[ra];
endmodule

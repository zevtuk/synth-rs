module dual(input rclk,wclk,we,input [1:0] ra,wa,input [7:0] wd,output logic [7:0] rd);
    logic [7:0] mem [0:3];
    always_ff @(posedge wclk) if (we) mem[wa] <= wd;
    always_ff @(posedge rclk) rd <= mem[ra];
endmodule

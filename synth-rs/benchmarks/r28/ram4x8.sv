// Functional model only. Coincident reads sample the old word.
module SYNTH_RAM4X8_RF(input RCLK,WCLK,WE,input [1:0] RA,WA,input [7:0] WD,output reg [7:0] RD);
    reg [7:0] row0,row1,row2,row3;
    always @(posedge WCLK) begin
        if (WE && WA==2'd0) row0 <= WD;
        if (WE && WA==2'd1) row1 <= WD;
        if (WE && WA==2'd2) row2 <= WD;
        if (WE && WA==2'd3) row3 <= WD;
    end
    always @(posedge RCLK)
        RD <= RA==2'd0 ? row0 : RA==2'd1 ? row1 : RA==2'd2 ? row2 : row3;
endmodule

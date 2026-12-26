`timescale 1ns/1ps
module tb;
    bit clk_pix, rst_pix;
    wire hsync, vsync, de, frame, line;
    wire signed [15:0] sx, sy;
    display_480p dut(.*);
    integer checks;
    task automatic tick(input bit reset, input integer pixel);
        integer col, row;
        logic [4:0] controls;
        begin
            rst_pix = reset;
            col = pixel % 800;
            row = pixel / 800;
            controls = reset ? 5'b11000 :
                {col < 16 || col >= 112, row < 10 || row >= 12,
                 row >= 45 && col >= 160, pixel == 0, col == 0};
            #4 clk_pix = 1;
            #1;
            if ({hsync,vsync,de,frame,line} !== controls ||
                sx !== col-160 || sy !== row-45)
                $fatal(1, "pixel=%0d xy=%0d,%0d controls=%b", pixel, sx, sy,
                       {hsync,vsync,de,frame,line});
            checks++;
            #5 clk_pix = 0;
        end
    endtask
    initial begin
        checks = 0;
        tick(1,0);
        for (integer i=0; i<420000; i++) tick(0,i);
        for (integer i=0; i<113; i++) tick(0,i);
        tick(1,0);
        tick(0,0);
        $display("PASS %0d",checks);
    end
endmodule

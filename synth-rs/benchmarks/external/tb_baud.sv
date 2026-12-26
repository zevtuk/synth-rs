`timescale 1ns/1ps
module tb;
    bit clk, rst;
    wire stb_baud, stb_sample;
    uart_baud dut(.*);
    longint unsigned phase;
    integer checks;
    initial begin
        checks = 0;
        for (integer i=0; i<65536; i++) begin
            rst = i == 0 || i == 21789 || i == 21790;
            phase = rst ? 0 : phase + 25770;
            #4 clk = 1;
            #1;
            // A carry occurs exactly when the new residue is below the increment.
            if ({stb_baud,stb_sample} !==
                {!rst && phase % 268435456 < 25770, !rst && phase % 16777216 < 25770})
                $fatal(1, "cycle=%0d strobes=%b", i, {stb_baud,stb_sample});
            checks++;
            #5 clk = 0;
        end
        $display("PASS %0d",checks);
    end
endmodule

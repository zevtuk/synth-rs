`timescale 1ns/1ps
module tb;
    bit clk, start;
    bit [7:0] rad;
    wire busy, valid;
    wire [7:0] root, rem;
    sqrt_int dut(.*);
    integer checks;
    task automatic tick(input bit launch, input integer data, result);
        integer r;
        begin
            start = launch;
            rad = data;
            #4 clk = 1;
            #1;
            if ({busy,valid} !== (result < 0 ? 2'b10 : 2'b01))
                $fatal(1,"cycle=%0d status=%b",checks,{busy,valid});
            if (result >= 0) begin
                r = 0;
                while ((r+1)*(r+1) <= result) r++;
                if (root !== r || rem !== result-r*r)
                    $fatal(1,"radicand=%0d root=%d rem=%d",result,root,rem);
            end
            checks++;
            #5 clk = 0;
        end
    endtask
    initial begin
        checks = 0;
        for (integer i=0; i<256; i++) begin
            tick(1,255-i,-1);
            tick(0,0,-1);
            tick(1,i,-1); // restart while busy
            repeat (3) tick(0,~i,-1);
            tick(0,0,i);
            tick(0,255,i); // idle holds the result
        end
        $display("PASS %0d",checks);
    end
endmodule

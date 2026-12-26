`timescale 1ns/1ps
module tb;
    bit clk, rst, en;
    bit [7:0] seed;
    wire [7:0] sreg;
    lfsr dut(.*);
    bit [7:0] state;
    integer checks;
    task automatic tick(input bit reset, enable, input bit [7:0] value);
        begin
            rst = reset;
            en = enable;
            seed = value;
            if (reset) state = value == 0 ? 255 : value;
            else if (enable)
                state = {state[0],state[7],state[6]^state[0],state[5]^state[0],
                         state[4]^state[0],state[3:1]};
            #4 clk = 1;
            #1;
            if (sreg !== state) $fatal(1, "cycle=%0d expected=%h got=%h",checks,state,sreg);
            checks++;
            #5 clk = 0;
        end
    endtask
    initial begin
        checks = 0;
        for (integer i=0; i<256; i++) begin
            tick(1,i[0],i);
            tick(0,0,~i);
            tick(0,1,0);
        end
        tick(1,1,1);
        repeat (255) tick(0,1,0);
        if (state != 1) $fatal(1,"period");
        $display("PASS %0d",checks);
    end
endmodule

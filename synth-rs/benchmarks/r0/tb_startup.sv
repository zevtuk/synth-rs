module tb_startup;
    reg clk=0, rst=1, d=1;
    wire y;
    startup dut(clk,rst,d,y);
    initial begin
        #1 clk=1; #1 if (y !== 0) $fatal(1,"reset failed");
        clk=0; rst=0;
        #1 clk=1; #1 if (y !== 1) $fatal(1,"load failed");
        $display("PASS: startup 0 1 after first reset edge");
    end
endmodule

module tb_accumulator;
    reg clk=0, rst_n=1, en=1;
    reg [7:0] a=255, b=1;
    wire [8:0] q;
    accumulator dut(clk,rst_n,en,a,b,q);
    task check(input [8:0] expected);
        #1 if (q !== expected) $fatal(1,"expected %d got %d",expected,q);
    endtask
    initial begin
        #1 clk=1; check(256);
        clk=0; en=0; a=0; #1 clk=1; check(256);
        en=1; rst_n=0; check(0); // between clock edges
        clk=0; #1 clk=1; check(0);
        rst_n=1; check(0);
        clk=0; #1 clk=1; check(1);
        $display("PASS: accumulator 256 256 0 0 0 1");
    end
endmodule

module tb_feedback;
    reg clk, rst, hold, d;
    wire q;
    feedback dut(clk,rst,hold,d,q);
    task check(input expected);
        if(q !== expected) $fatal(1,"expected %b got %b",expected,q);
    endtask
    initial begin
        clk=0; rst=0; hold=1; d=1;
        #1 rst=1; #1 check(0);
        rst=0; hold=0; #1 check(0);
        clk=1; #1 check(1);
        clk=0; hold=1; d=0; #1 clk=1; #1 check(1);
        clk=0; #1 rst=1; #1 check(0);
        d=1; hold=0; #1 clk=1; #1 check(0);
        rst=0; #1 check(0);
        clk=0; #1 clk=1; #1 check(1);
        $display("PASS: feedback async assertion, priority and release");
    end
endmodule

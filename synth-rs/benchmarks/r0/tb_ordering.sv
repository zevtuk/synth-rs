module tb_ordering;
    reg clk=0, rst_n=1, a=0, b=1;
    wire x,y,p,q;
    ordering dut(clk,rst_n,a,b,x,y,p,q);
    task check(input [1:0] state);
        #1 if ({x,y,p,q} !== {b,a,state}) $fatal(1,"bad ordering %b",{x,y,p,q});
    endtask
    initial begin
        #1 rst_n=0; check(2'b01);
        rst_n=1; #1 clk=1; check(2'b10);
        clk=0; #1 clk=1; check(2'b01);
        clk=0; a=1; b=0; #1 clk=1; check(2'b00);
        $display("PASS: ordering 01 10 01 00");
    end
endmodule

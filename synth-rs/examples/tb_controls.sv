module tb_controls;
    reg clk, arst, srst_n, hold, d;
    wire [2:0] count, sample;
    wire raw;
    controls dut(clk, arst, srst_n, hold, d, count, sample, raw);

    task check(input [2:0] c, s, input r);
        if ({count,sample,raw} !== {c,s,r})
            $fatal(1, "expected %b got %b", {c,s,r}, {count,sample,raw});
    endtask

    initial begin
        clk=0; arst=0; srst_n=0; hold=0; d=0;
        #1 arst=1; #1 clk=1; #1 clk=0; #1 check(6,3,0);
        arst=0; srst_n=1; d=1;
        #1 clk=1; #1 check(7,7,0);
        clk=0; #1 check(7,7,1);
        d=0; #1 clk=1; #1 check(0,0,1);
        clk=0; #1 hold=1;
        #1 clk=1; #1 check(0,0,0);
        arst=1; srst_n=0; #1 check(6,0,0);
        clk=0; #1 clk=1; #1 check(6,3,0);
        $display("PASS: tb_controls");
    end
endmodule

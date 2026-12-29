module tb;
    logic [3:0] a;
    logic b;
    wire [3:0] y;
    wire flag;
    settled dut(a,b,y,flag);
    initial begin
        a=0; b=0; #6;
        a=1; #1;
`ifdef TIMED_SOURCE
        if (y !== 4'b1100 || flag !== 0) $fatal(1,"expected old value in flight");
`else
        if (y !== 4'b1101 || flag !== 1) $fatal(1,"expected zero delay");
`endif
        #5;
        for (int i=0;i<32;i++) begin
            {a,b}=i[4:0]; #6;
            if ({y,flag} !== {2'b11,a[1:0],a[0]^b}) $fatal(1,"settled mismatch %d",i);
        end
`ifdef TIMED_SOURCE
        a=4'bxxx1; b=0; #6;
        if (y !== 4'b11x1 || flag !== 1) $fatal(1,"observable input X");
        a=4'bzz00; #6;
        if (y !== 4'b1100 || flag !== 0) $fatal(1,"masked input Z");
`endif
        $display("PASS settled");
        $finish;
    end
endmodule

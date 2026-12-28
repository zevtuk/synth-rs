module tb;
    logic [3:0] a,b;
    logic skip;
    wire [3:0] first,second,total,nested;
    calls dut(a,b,skip,first,second,total,nested);
    logic [3:0] expected [0:15];
    logic [3:0] sum;
    initial begin
        for(int i=0;i<16;i++) expected[i] = i==0 ? 4'd3 :
            (i<8 ? i[3:0]+4'd1 : 4'd15-i[3:0]);
        for(int i=0;i<512;i++) begin
            {a,b,skip}=i[8:0];
            #1;
            sum = a + expected[skip ? a : b];
            if(first !== (skip ? a : a^b) || second !== (skip ? 4'd0 : sum) ||
               total !== sum || nested !== expected[expected[b]])
                $fatal(1,"case %0d got %h %h %h %h",i,first,second,total,nested);
        end
        $display("PASS 512");
        $finish;
    end
endmodule

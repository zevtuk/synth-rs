module tb;
    logic [1:0] a,b,c,req,grant,seen;
    wire [1:0] requests,grants,x,y;
    buses dut(a,b,c,requests,grants,x,y);
    initial begin
        for (int i=0;i<64;i++) begin
            {a,b,c}=i[5:0]; #1;
            req=a|b|c;
            grant=~a & ~b & c;
            seen=req ^ {grant[0],grant[1]};
            if ({requests,grants,x,y} !== {req,grant,seen,seen})
                $fatal(1,"resolved bus mismatch %d",i);
        end
        $display("PASS buses"); $finish;
    end
endmodule

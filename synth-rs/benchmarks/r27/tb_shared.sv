module tb;
    logic [1:0] a,b;
    wire [1:0] x,y;
    shared dut(a,b,x,y);
    initial begin
        for (int i=0;i<16;i++) begin
            {a,b}=i[3:0]; #1;
            if (x !== (a|b) || y !== (a|b))
                $fatal(1,"shared mismatch %d",i);
        end
        $display("PASS shared"); $finish;
    end
endmodule

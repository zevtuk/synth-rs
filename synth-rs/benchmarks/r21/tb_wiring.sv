module tb;
    logic [3:0] a,b;
    wire [3:0] y;
    wire [7:0] gates;
    wiring dut(a,b,y,gates);
    logic p,q;
    initial begin
        for(int i=0;i<256;i++) begin
            {a,b}=i[7:0]; #1;
            p=a[3]; q=b[0];
            if(y!==~(a^b) || gates!=={!p,p,p==q,!(p|q),!(p&q),p!=q,p|q,p&q})
                $fatal(1,"gate or binding mismatch %d",i);
        end
        $display("PASS wiring"); $finish;
    end
endmodule

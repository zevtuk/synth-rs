module tb;
    logic [3:0] a;
    wire [3:0] y;
    datapath dut(a,y);
    initial begin
        for(int i=0;i<16;i++)begin
            a=i[3:0];#1;
            if(y!=={a[3],a[3]^a[2],a[2]^a[1],a[1]^a[0]})$fatal(1,"gray %d",i);
        end
        $display("PASS datapath");$finish;
    end
endmodule

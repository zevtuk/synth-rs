module tb;
    logic ca,cb,ra,rb_n,d,a,b;
    wire x,y;
    boot dut(ca,cb,ra,rb_n,d,x,y);
    initial begin
        ca=0;cb=0;ra=1;rb_n=0;d=0;
        for (int order=1;order<=3;order++) begin
            ra=1;rb_n=0; #1;
            {ca,cb}=order[1:0]; #1; ca=0;cb=0; #1;
            {ca,cb}=~order[1:0]; #1; ca=0;cb=0;
            a=0;b=1;
            if ({x,y}!=={a,b}) $fatal(1,"boot order %d",order);
            for (int i=0;i<32;i++) begin
                {ra,rb_n,d}=i[4:2]; #1;
                if (i[0]) b=rb_n?a:1;
                if (i[1]) a=ra?0:d;
                {ca,cb}=i[1:0]; #1;
                if ({x,y}!=={a,b}) $fatal(1,"boot mismatch %d",i);
                ca=0;cb=0;
            end
        end
        $display("PASS boot"); $finish;
    end
endmodule

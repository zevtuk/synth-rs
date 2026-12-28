module tb;
    logic [3:0] a;
    wire [1:0] y;
    wire match,miss;
    decode dut(a,y,match,miss);
    initial begin
        for(int i=0;i<16;i++)begin
            a=i[3:0];#1;
            if(y!==(a[3]?2'd1:a[2]&&!a[0]?2'd2:2'd0) ||
               match!==(a==9||a==13) || miss!==(a!=6&&a!=14)) $fatal(1,"decode %d",i);
        end
`ifdef FOUR_STATE
        a=4'bx001;#1;
        if(match!==1'bx)$fatal(1,"unknown input was lost");
        a=4'b0001;#1;
        if(match!==0)$fatal(1,"zero substitution control");
`endif
        $display("PASS decode");$finish;
    end
endmodule

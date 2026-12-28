module tb;
    logic [3:0] req,mask;
    logic [1:0] mode;
    wire valid;
    wire [1:0] idx;
    wire [3:0] grant;
    control dut(req,mask,mode,valid,idx,grant);
    logic [3:0] hit,expected;
    logic [1:0] pos;
    initial begin
        for (int i=0;i<1024;i++) begin
            {req,mask,mode}=i[9:0];
            #1;
            hit=req & mask;
            pos=0;
            for (int j=0;j<4;j++) if (hit[j]) pos=j[1:0];
            expected=mode==0 ? (4'd1 << pos) : mode==1 ? hit : mode==2 ? req : mask;
            if (hit == 0) expected=0;
            if ({valid,idx,grant} !== {|hit,pos,expected})
                $fatal(1,"case %0d valid=%b idx=%d grant=%b",i,valid,idx,grant);
        end
        $display("PASS 1024");
        $finish;
    end
endmodule

module tb;
    logic clk,wa,ra,wb,we;
    logic [1:0] be;
    logic [15:0] d,e,rows[0:1],prior,held;
    wire [15:0] async_q,old_q,new_q,held_q;
    store dut(clk,wa,ra,wb,be,we,d,e,async_q,old_q,new_q,held_q);
    initial begin
        clk=0;
        for(int i=0;i<259;i++) begin
            {wa,ra,wb,we,be}=i[5:0];
            if(i<3)begin wa=i[0];ra=0;we=0;be=i<2?3:0;end
            d=16'had42^(16'(i)*16'h3269); e=~d;
            #1;
            prior=rows[ra];
            if(i>=2 && async_q!==prior)$fatal(1,"async %d",i);
            if(wa!=ra || be==0)if(!we || wb!=ra)held=prior;
            if(be[0])rows[wa][7:0]=d[7:0];
            if(be[1])rows[wa][15:8]=d[15:8];
            if(we)rows[wb]=e;
            clk=1; #1;
            if(i>=2 && {async_q,old_q,new_q,held_q}!=={rows[ra],prior,rows[ra],held})
                $fatal(1,"row/lane collision %d",i);
            clk=0; #1;
        end
        $display("PASS store");$finish;
    end
endmodule

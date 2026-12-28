module tb;
    logic clk,rst;
    logic [3:0] d,ref_q;
    logic [1:0] valid,stall;
    wire [1:0] ready;
    wire [3:0] q;
    channels dut(clk,rst,d,valid,stall,ready,q);
    initial begin
        clk=0; rst=0; ref_q=0; #1; rst=1; #1;
        for(int i=0;i<512;i++) begin
            {rst,d,valid,stall}=i[8:0]; #1;
            if (rst) ref_q=0;
            if(q!==ref_q || ready!==~stall) $fatal(1,"before edge %d",i);
            clk=1; #1;
            for(int j=0;j<2;j++)
                if(!rst && valid[j] && !stall[j])ref_q[2*j+:2]=d[2*j+:2];
            if(q!==ref_q) $fatal(1,"after edge %d",i);
            clk=0; #1;
        end
        $display("PASS channels"); $finish;
    end
endmodule

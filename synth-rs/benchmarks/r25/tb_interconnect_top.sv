module tb;
    logic clk,d,v,r,drop;
    wire ready,valid,data_out;
    interconnect_top dut(clk,d,v,r,drop,ready,valid,data_out);
    initial begin
        for(int i=0;i<32;i++)begin
            {clk,d,v,r,drop}=i[4:0];#1;
            if({ready,valid,data_out}!=={r|drop,v&~drop,d})$fatal(1,"filter %d",i);
        end
        $display("PASS interconnect_top");$finish;
    end
endmodule

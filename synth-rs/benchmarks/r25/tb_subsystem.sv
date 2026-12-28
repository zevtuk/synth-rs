module tb;
    logic clk,rst_n,valid,capture,addr,inc;
    logic [3:0] d,c,mem[0:1];
    wire ready;
    wire [3:0] count,saved;
    subsystem dut(clk,rst_n,valid,capture,addr,inc,d,ready,count,saved);
    initial begin
        clk=0;rst_n=1;#1;rst_n=0;#1;c=0;
        for(int i=0;i<514;i++) begin
            {rst_n,valid,capture,addr,inc,d}=i[8:0];
            if(i<2)begin capture=1;addr=i[0];end
            #1;
            if(!rst_n)c=0;
            if(capture)mem[addr]=c;
            if(rst_n)c=valid?d:c+{3'b0,inc};
            clk=1;#1;
            if({ready,count,saved}!=={rst_n,c,mem[addr]})$fatal(1,"CSR mismatch %d",i);
            clk=0;#1;
        end
        $display("PASS subsystem");$finish;
    end
endmodule

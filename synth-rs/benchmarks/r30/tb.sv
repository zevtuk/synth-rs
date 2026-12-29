module tb;
    reg clk,rst_n;
    reg [31:0] insn,rdata;
    wire [31:0] pc,addr,wdata,result;
    wire [3:0] wstrb;
    wire load,trap,retire;
    wire [4:0] rd;
    rv32 dut(clk,rst_n,insn,rdata,pc,addr,wdata,wstrb,load,trap,retire,rd,result);

    integer fd,n,cycles,retired;
    reg [31:0] here,next_pc,value,address,data;
    reg [4:0] dest;
    reg reading,fault;
    reg [3:0] mask;
    initial begin
        clk=0; rst_n=1; insn=0; rdata=0; cycles=0; retired=0;
        #1; rst_n=0; #1;
        if ({pc,rd,wstrb,load,trap,retire} !== 0) $fatal(1,"reset");
        rst_n=1;
        fd=$fopen("trace.txt","r");
        if (!fd) $fatal(1,"no trace");
        while (!$feof(fd)) begin
            n=$fscanf(fd,"%h %h %h %h %h %h %h %h %h %h %h\n",
                here,insn,rdata,next_pc,dest,value,reading,address,mask,data,fault);
            if(n!=11) $fatal(1,"malformed trace");
            #1;
            if ({pc,rd,load,wstrb,trap,retire} !== {here,dest,reading,mask,fault,~fault})
                $fatal(1,"control cycle %d pc=%h insn=%h rd=%d load=%b mask=%h trap=%b",cycles,pc,insn,rd,load,wstrb,trap);
            if (dest!=0 && result!==value)
                $fatal(1,"cycle %d insn=%h x%d expected %h got %h",cycles,insn,rd,value,result);
            if ((reading || mask!=0) && addr!==address) $fatal(1,"address cycle %d",cycles);
            for (integer j=0;j<4;j=j+1)
                if (mask[j] && wdata[8*j+:8]!==data[8*j+:8]) $fatal(1,"store cycle %d",cycles);
            if(retire) retired=retired+1;
            clk=1; #1;
            if (pc!==next_pc) $fatal(1,"cycle %d next PC %h expected %h",cycles,pc,next_pc);
            clk=0; #1; cycles=cycles+1;
        end
        $display("PASS rv32 %0d cycles %0d retired",cycles,retired);
        $finish;
    end
endmodule

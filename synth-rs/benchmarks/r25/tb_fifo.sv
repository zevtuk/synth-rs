module tb;
    logic clk,rst_n,clear,flush,push,pop;
    logic [3:0] data,queue[0:1];
    wire full,empty;
    wire [1:0] usage;
    wire [3:0] head;
    fifo dut(clk,rst_n,clear,flush,push,pop,data,full,empty,usage,head);
    integer n;
    logic put,take;
    initial begin
        clk=0;rst_n=1;#1;rst_n=0;#1;rst_n=1;n=0;
        for(int i=0;i<1024;i++)begin
            clear=(i%61==0); flush=(i%47==0);
            push=(i%5<3);pop=(i%13>=6);
            data=i[3:0];#1;
            put=push&&n<2;take=pop&&n>0;
            if(take)begin queue[0]=queue[1];n=n-1;end
            if(put)begin queue[n]=data;n=n+1;end
            if(clear||flush)n=0;
            clk=1;#1;
            if(full!==(n==2)||empty!==(n==0)||usage!==n[1:0]||(n>0&&head!==queue[0]))
                $fatal(1,"FIFO mismatch %d",i);
            clk=0;#1;
        end
        $display("PASS fifo");$finish;
    end
endmodule

module tb;
    reg clk=0, rst, s_axis_tvalid;
    reg [7:0] s_axis_tdata;
    reg [15:0] prescale;
    wire txd, busy, s_axis_tready;
    uart_tx dut(.*);
    integer count=0;
    task automatic tick(input bit ready, line, active);
        begin
            #1; clk=1; #1;
            if ({s_axis_tready,txd,busy}!=={ready,line,active})
                $fatal(1,"cycle=%0d data=%h observed=%b expected=%b",count,s_axis_tdata,
                       {s_axis_tready,txd,busy},{ready,line,active});
            clk=0;
            count++;
        end
    endtask
    initial begin
        s_axis_tvalid=1;
        s_axis_tdata=8'hff;
        prescale=1;
        rst=1;
        tick(0,1,0);
        rst=0;
        tick(1,0,1);
        repeat (7) tick(0,0,1);
        repeat (3) tick(0,1,1);
        rst=1;
        tick(0,1,0);
        for (integer i=0; i<256; i++) begin
            rst=0;
            s_axis_tvalid=1;
            s_axis_tdata=i;
            prescale=1+i%2;
            tick(i==0,0,1);
            s_axis_tvalid=0;
            s_axis_tdata=~i;
            repeat (8*prescale-1) tick(0,0,1);
            for(integer j=0;j<8;j++)
                repeat (8*prescale) tick(0,i[j],1);
            repeat (8*prescale+1) tick(0,1,1);
            tick(1,1,0);
        end
        $display("PASS %0d",count);
    end
endmodule

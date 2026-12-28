module fifo(input clk,rst_n,clear,flush,push,pop,input [3:0] data,
            output full,empty,output [1:0] usage,output [3:0] head);
    cc_fifo #(.DataWidth(4),.Depth(2)) u(clk,rst_n,clear,flush,full,empty,usage,data,push,head,pop);
endmodule

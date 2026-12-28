module channels(input clk,rst,input [3:0] d,input [1:0] valid,stall,output [1:0] ready,output [3:0] q);
    logic [1:0] first,second;
    assign ready=~stall;
    assign q={second,first};
    always_ff @(posedge clk or posedge rst)
        if(rst) first<=0; else if(valid[0]&&!stall[0])first<=d[1:0];
    always_ff @(posedge clk or posedge rst)
        if(rst) second<=0; else if(valid[1]&&!stall[1])second<=d[3:2];
endmodule

interface channel #(parameter int W=2);
    logic [W-1:0] data;
    logic valid, ready;
    modport sink(input data,valid,output ready);
endinterface
module sink(input clk,rst,input [1:0] stall, channel.sink bus [0:1],output wire [3:0] q);
    for(genvar i=0;i<2;i++) begin: lanes
        assign bus[i].ready=!stall[i];
        logic [1:0] value;
        assign q[2*i+:2]=value;
        always_ff @(posedge clk or posedge rst) begin
            if(rst) value<=0;
            else if(bus[i].valid && bus[i].ready) value<=bus[i].data;
        end
    end
endmodule
module channels(input clk,rst,input [3:0] d,input [1:0] valid,stall,output [1:0] ready,output [3:0] q);
    channel #(.W(2)) link [0:1]();
    for(genvar i=0;i<2;i++) begin: bind_lane
        assign link[i].valid=valid[i];
        assign link[i].data=d[2*i+:2];
        assign ready[i]=link[i].ready;
    end
    sink u(clk,rst,stall,link,q);
endmodule

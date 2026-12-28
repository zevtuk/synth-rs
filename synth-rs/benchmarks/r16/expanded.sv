module arrays(input [7:0] data, input [2:0] idx, input signed [1:0] pos,
              output [7:0] copied, output [1:0] picked,
              output [4:0] edited, output guarded,
              output [1:0] down, up);
    assign copied = data;
    assign picked = idx[1] ? (idx[0] ? data[3:2] : data[1:0])
                            : (idx[0] ? data[7:6] : data[5:4]);
    assign guarded = idx==0 ? data[0] : idx==1 ? data[1] :
                     idx==2 ? data[2] : idx==3 ? data[3] : idx==4 ? data[4] : 1'b0;
    wire [4:0] first = {idx==4 ? data[7] : data[4], idx==3 ? data[7] : data[3],
                        idx==2 ? data[7] : data[2], idx==1 ? data[7] : data[1],
                        idx==0 ? data[7] : data[0]};
    assign edited = idx[1:0]==0 ? {first[4:2],data[6:5]} :
                    idx[1:0]==1 ? {first[4:3],data[6:5],first[0]} :
                    idx[1:0]==2 ? {first[4],data[6:5],first[1:0]} :
                                  {data[6:5],first[2:0]};
    assign down = pos[1] ? (pos[0] ? data[2:1] : data[1:0])
                         : (pos[0] ? data[4:3] : data[3:2]);
    assign up = pos[1] ? (pos[0] ? data[3:2] : data[4:3])
                       : (pos[0] ? data[1:0] : data[2:1]);
endmodule

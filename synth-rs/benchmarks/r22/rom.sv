module rom(input [1:0] addr,output [7:0] y);
    logic [7:0] data[0:3];
    initial $readmemh("data.hex",data);
    assign y=data[addr];
endmodule

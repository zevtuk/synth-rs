module views(input [3:0] data, input enable, output [1:0] y, output ack);
    wire [1:0] mix = data[3:2] ^ data[1:0];
    assign y = enable ? mix : 2'b00;
    assign ack = |mix;
endmodule

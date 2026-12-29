interface link;
    logic [3:0] data;
    logic en, ack;
    wire [1:0] mix = data[3:2] ^ data[1:0];
    modport sink(input .payload(mix), .valid(en), output .ready(ack));
endinterface
module sink(link.sink p, output [1:0] y);
    assign y = p.valid ? p.payload : 2'b00;
    assign p.ready = |p.payload;
endmodule
module views(input [3:0] data, input enable, output [1:0] y, output ack);
    link channel();
    assign channel.data = data;
    assign channel.en = enable;
    sink u(channel,y);
    assign ack = channel.ack;
endmodule

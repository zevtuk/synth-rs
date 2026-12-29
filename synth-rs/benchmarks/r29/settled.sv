module settled(input [3:0] a, input b, output [3:0] y, output flag);
    wire [3:0] masked;
    assign (strong1, weak0) #2 masked = (a & 4'bxz11) & 4'b0011;
    assign #1 y = (masked | 4'bzx00) | 4'b1100;
    xor (pull1,pull0) #2 g(flag, y[0], b);
    // synopsys translate_off
    initial $display("simulation only");
    // synopsys translate_on
endmodule

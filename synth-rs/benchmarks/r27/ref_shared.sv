module shared(input [1:0] a,b, output [1:0] x,y);
    assign x = a | b;
    assign y = a | b;
endmodule

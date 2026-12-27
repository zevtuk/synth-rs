module casts(input [3:0] a, input signed [3:0] b,
             output [7:0] sx, zx, sum, output less, output [1:0] low);
    assign sx = $signed(a);
    assign zx = $unsigned(b);
    assign sum = $signed(a + 4'd1);
    assign less = $signed(a) < b;
    assign low = $unsigned(b);
endmodule

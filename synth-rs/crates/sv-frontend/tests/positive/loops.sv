module flag();
endmodule

module reverse_bits (input [3:0] a, output [3:0] y);
    genvar i, j;
    wire [3:0] t;
    for (i = 0; i < 4; i = i + 1)
        assign t[i] = a[3-i];
    for (j = 3; j >= 0; j--) begin : outputs
        assign y[j] = t[j];
    end : outputs
    flag marker();
endmodule

module steps;
    for (genvar i = 0; i < 2; ++i) begin : up
        flag u();
    end
    for (genvar j = 1; j >= 0; --j) begin : down
        flag u();
    end
    for (genvar k = 0; k < 4; k += 2) begin : even
        flag u();
    end
    for (genvar n = 3; n >= 0; n -= 2) begin : odd
        flag u();
    end
endmodule

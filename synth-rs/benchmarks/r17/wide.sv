module wide(input signed [31:0] a,b, output signed [31:0] q,r,cube,shifted);
    assign q = b != 0 ? a / b : 0;
    assign r = b == 0 ? 0 : a % b;
    assign cube = a ** 3;
    assign shifted = a >>> b[5:0];
endmodule

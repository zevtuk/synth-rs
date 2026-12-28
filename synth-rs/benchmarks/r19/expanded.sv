module calls(input [3:0] a,b, input skip,
             output [3:0] first, second, total, nested);
    wire [3:0] f = b[3] ? ~b : b == 0 ? 4'd3 : b + 4'd1;
    wire [3:0] g = a[3] ? ~a : a == 0 ? 4'd3 : a + 4'd1;
    assign first = skip ? a : (a ^ b);
    assign second = skip ? 4'd0 : a + f;
    assign total = a + (skip ? g : f);
    assign nested = f[3] ? ~f : f == 0 ? 4'd3 : f + 4'd1;
endmodule

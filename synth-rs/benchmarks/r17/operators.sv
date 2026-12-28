module operators(input signed [3:0] a, input signed [2:0] b,
                 output signed [3:0] q, r, shifted,
                 output [3:0] uq, ur, power, left,
                 output [6:0] stream, forward,
                 output [5:0] flags);
    assign q = b != 0 ? a / b : 4'sd0;
    assign r = b == 0 ? 4'sd0 : a % b;
    assign uq = $unsigned(a) / 4'd3;
    assign ur = $unsigned(a) % 4'd3;
    assign power = a ** $unsigned(b);
    assign shifted = a >>> $unsigned(b);
    assign left = a << $unsigned(b);
    assign stream = {<<2{a,b}};
    assign forward = {>>{a,b}};
    assign flags = {^a, ~&b, |{2{a}}, a < b, a === b, a !== b};
endmodule

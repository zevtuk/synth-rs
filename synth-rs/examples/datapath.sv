module datapath(input [15:0] v, output [47:0] y);
    wire signed [7:0] a;
    wire signed [6:0] b;
    wire sel;
    wire signed [14:0] product;
    wire signed [8:0] sum, diff;
    assign {a,b,sel}=v;
    assign product=a*b;
    assign sum=a+b;
    assign diff=a-b;
    assign y={product,sum,diff,sel ? -a : ~a, ^a, !b, &b, product[5:2]};
endmodule

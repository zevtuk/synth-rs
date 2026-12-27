module echo #(parameter W=4)(input [W-1:0] d, output [W-1:0] q);
    assign q = d ^ {W{d[W-1]}};
endmodule
module ports(input [5:0] d, output [7:0] small_out, output [3:0] wide_out,
             output [1:0] lane);
    wire [1:0][2:0] packed_d;
    assign packed_d = d;
    assign lane = {packed_d[1][0],packed_d[0][2]};
    echo #(.W(4)) u0(.d(d),.q(small_out));
    echo #(.W(8)) u1(d,wide_out);
endmodule

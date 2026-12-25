module lane #(parameter INVERT = 0) (input wire a, output wire y);
    if (INVERT) assign y = ~a;
    else assign y = a;
endmodule

module bank #(parameter integer W = 4, FLIP = 1)
    (input wire [W-1:0] a, output wire [W-1:0] y);
    generate
        for (genvar i = 0; i < W; i++) begin : lanes
            if (FLIP && (i == 0)) begin : invert
                lane #(.INVERT(1)) u (.a(a[i]), .y(y[i]));
            end else begin : pass
                lane #(0) u (a[i], y[i]);
            end
        end
    endgenerate
endmodule

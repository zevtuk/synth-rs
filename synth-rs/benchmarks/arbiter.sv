// Fixed-priority bus arbiter. Bit zero wins simultaneous requests.
module arbiter #(parameter W = 8)
    (input [W-1:0] req, output [W-1:0] grant, output busy);
    assign grant = req & (~req + 1'b1);
    assign busy = |req;
endmodule

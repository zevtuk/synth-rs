module pipeline #(
    parameter int W = 8, N = W + 1,
    parameter logic [W-1:0] RESET = '0
) (
    input logic clk, enable,
    input logic signed [W-1:0] a, b,
    input wire [1:0] sel,
    output logic [W-1:0] q,
    output wire carry
);
    localparam integer MSB = N - 1;
    wire signed [MSB:0] x, y;
    logic [W-1:0] d;
    reg flag;
    assign x = a;
    assign y = b;
    assign carry = flag;
    always_comb begin
        flag = 1'b0;
        case (sel)
            2'd0, 2'd1: {flag, d} = x + y;
            2'd2: d = a;
            default: begin
                d = b;
                flag = a <= b;
            end
        endcase
    end
    always_ff @(posedge clk)
        if (enable) q <= d;
        else q <= RESET;
endmodule

module sample(input clk, d, output reg q);
    always_ff @(negedge clk) q <= d;
endmodule

module lane(input a, output y);
    assign y = ~a;
endmodule

module specialize #(parameter type T = sizes::small_t, parameter int DEPTH = 1)
    (input T a, output wire T y, output [2:0] bits);
    import sizes::address_bits;
    typedef T word_t;
    localparam int WIDTH = $bits(word_t);
    localparam int AW = address_bits(DEPTH);
    function automatic int offset(input int i);
        return i + 1;
    endfunction
    assign bits = AW;
    for (genvar i = 0; i < WIDTH; i++) begin : g
        if (offset(i) <= AW) begin : invert
            lane u(.a(a[i]), .y(y[i]));
        end else begin : pass
            assign y[i] = a[i];
        end
    end
endmodule

module top #(parameter int D = sizes::DEPTH) (input [2:0] a, input [4:0] b, output [2:0] x,
           output [4:0] y, output [2:0] ax, by);
    import sizes::*;
    specialize #(.T(small_t)) narrow(a, x, ax);
    specialize #(.T(sizes::large_t), .DEPTH(D)) wide(b, y, by);
endmodule

// Exercise wire aliases, two tie values and generated-name collisions.
module mapped_ports(input _u0, input [1:0] _n2, output [6:0] y, output copy);
    wire selected;
    assign selected = _u0 ? _n2[1] : _n2[0];
    assign y = {1'b1, selected, _n2[0], 1'b0, selected, _u0, 1'b1};
    assign copy = selected;
endmodule

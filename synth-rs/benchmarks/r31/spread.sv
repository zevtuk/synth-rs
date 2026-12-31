// Reduced Ibex zero-count mask. Each step must read the previous update.
module spread(input logic [31:0] a, output logic [31:0] y);
    always_comb begin
        y = a;
        y |= y << 1;
        y |= y << 2;
        y |= y << 4;
        y |= y << 8;
        y |= y << 16;
        y = ~y;
    end
endmodule

// Named keys, defaults, nested positional values and repeated groups.
module array_pattern(input logic [1:0] a, b, c, input logic en,
                     output logic [23:0] y);
    logic [1:0] down [5:2];
    logic [1:0] up [1:4];
    logic [1:0] rows [0:1][1:0];

    always_comb begin
        down = '{2:b, 5:a, default:c};
        up = '{2{b,a}};
        rows = '{'{a,c}, '{default:'0}};
        rows[1][0] = rows[0][1] ^ rows[0][0];
        if (en) down[4] = rows[1][0];
        y = {down[5], down[4], down[3], down[2],
             up[1], up[2], up[3], up[4],
             rows[0][1], rows[0][0], rows[1][1], rows[1][0]};
    end
endmodule

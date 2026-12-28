module packet(input [7:0] data, output [7:0] flat, edited, defaults, positional,
              output [5:0] ext, output match, output [1:0] lanes);
    assign flat = data;
    assign edited = {data[7:6], ~data[5:3], data[2], data[7], data[0]};
    assign defaults = {5'b0, data[5:3]};
    assign positional = {data[1:0], data[4:2], data[7:5]};
    assign ext = {{3{data[5]}}, data[5:3]};
    assign match = data[7:6] == 2'b10;
    assign lanes = {data[5], data[2]};
endmodule

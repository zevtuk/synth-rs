module copy_rows(input logic [1:0] src [0:1][1:0],
                 output logic [1:0] dst [0:1][1:0]);
    always_comb dst = src;
endmodule

module arrays(input [7:0] data, input [2:0] idx, input signed [1:0] pos,
              output [7:0] copied, output [1:0] picked,
              output logic [4:0] edited, output logic guarded,
              output [1:0] down, up);
    wire [1:0] rows [0:1][1:0];
    wire [1:0] out_rows [0:1][1:0];
    assign rows[0][1] = data[7:6];
    assign rows[0][0] = data[5:4];
    assign rows[1][1] = data[3:2];
    assign rows[1][0] = data[1:0];
    copy_rows u(rows, out_rows);
    assign copied = {out_rows[0][1], out_rows[0][0], out_rows[1][1], out_rows[1][0]};
    assign picked = out_rows[idx[1]][idx[0]];

    wire table_bits [0:4];
    for (genvar i=0; i<5; i++) assign table_bits[i] = data[i];
    always_comb begin
        guarded = 0;
        edited = data[4:0];
        if (idx < 3'd5) begin
            guarded = table_bits[idx];
            edited[idx] = data[7];
        end
        edited[idx[1:0] +: 2] = data[6:5];
    end
    wire [-2:2] asc = data[4:0];
    wire [2:-2] desc = data[4:0];
    typedef logic signed [31:0] index_t;
    assign up = asc[index_t'(pos) +: 2];
    assign down = desc[index_t'(pos) +: 2];
endmodule

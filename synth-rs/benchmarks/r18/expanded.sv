module control(input [3:0] req, mask, input [1:0] mode,
               output valid, output [1:0] idx, output [3:0] grant);
    wire [3:0] hit = req & mask;
    assign valid = |hit;
    assign idx = hit[3] ? 2'd3 : hit[2] ? 2'd2 : hit[1] ? 2'd1 : 2'd0;
    assign grant = !valid ? 4'd0 : mode == 2'd0 ? (4'd1 << idx) :
                   mode == 2'd1 ? hit : mode == 2'd2 ? req : mask;
endmodule

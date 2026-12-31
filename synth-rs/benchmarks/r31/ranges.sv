module ranges(input bit [2:0] x, lo, hi, output logic [4:0] hit);
    assign hit[0] = x inside {[lo:hi]};
    assign hit[1] = x inside {lo, 3'd3, [3'd5:3'd7]};
    assign hit[2] = $signed(x) inside {[-3'sd2:3'sd1]};
    assign hit[3] = x inside {3'b1?0, 3'b01?};
    assign hit[4] = x inside {[3'd6:3'd1]};
endmodule

module pop16(input logic [15:0] data_i, output logic [4:0] popcount_o);
    cc_popcount #(.InputWidth(16)) count (.data_i(data_i), .popcount_o(popcount_o));
endmodule

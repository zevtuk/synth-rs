module datapath(input [3:0] a,output [3:0] y);
    cc_binary_to_gray #(.Width(cc_pkg::idx_width(16))) gray(a,y);
endmodule

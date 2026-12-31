module unique_overlap(input logic sel, negate, output logic [1:0] y);
    always_comb begin
        unique case (1'b1)
            sel:     y = 2'd1;
            negate:  y = 2'd2;
            default: y = 2'd0;
        endcase
    end
endmodule

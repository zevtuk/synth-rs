module unique_select(input [1:0] sel, input a, b, output logic y);
    always_comb begin
        y = 0;
        unique case (1'b1)
            sel == 1: y = a;
            sel == 2: y = b;
            default: ;
        endcase
    end
endmodule

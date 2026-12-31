module guarded_case(input logic [3:0] a, output logic y);
    always_comb begin
        y = a[3];
        if (a[0] ^ a[1]) begin
            unique case (1'b1)
                a[0]: y = a[2];
                a[1]: y = ~a[2];
            endcase
        end
    end
endmodule

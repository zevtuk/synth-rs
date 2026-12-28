module control(input [3:0] req, mask, input [1:0] mode,
               output logic valid, output logic [1:0] idx,
               output logic [3:0] grant);
    always_comb begin : choose
        logic [3:0] eligible;
        eligible = req & mask;
        valid = 0;
        idx = 0;
        grant = 0;
        foreach (req[i]) begin
            if (!eligible[i]) continue;
            unique case (mode)
                2'd0: grant[i] = 1;
                2'd1: grant = eligible;
                default: begin
                    priority if (mode == 2'd2) grant = req;
                    else grant = mask;
                end
            endcase
            valid = 1;
            idx = i[1:0];
            break;
        end
    end
endmodule

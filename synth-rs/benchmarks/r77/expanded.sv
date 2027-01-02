module update(input clk, input sel, input [7:0] base,
              input [3:0] a,b, output logic [7:0] y, output logic idx);
    always_comb begin
        y = base;
        case (sel)
            0: y[3:0] = a+b;
            default: y[7:4] = a+b;
        endcase
        idx = sel^a[0];
    end
endmodule

module update(input clk, input sel, input [7:0] base,
              input [3:0] a,b, output logic [7:0] y, output logic idx);
    always_comb begin
        y = base;
        idx = sel;
        {idx,y[idx*4+:4]} = {sel^a[0],a+b};
    end
endmodule

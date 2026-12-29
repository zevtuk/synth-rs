module decrement(input [4:0] a, input en, output logic [4:0] y);
    always_comb begin
        y = a;
        if (en) y -= 5'd1;
    end
endmodule

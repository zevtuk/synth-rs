module ordering(input clk, rst_n, a, b, output logic x, y, p, q);
    always_comb begin
        x = a;
        y = x;
        x = b;
    end
    always_ff @(negedge rst_n or posedge clk) begin
        if (!rst_n) begin p <= 0; q <= 1; end
        else begin
            p <= q;
            q <= p;
            if (a) p <= b;
        end
    end
endmodule

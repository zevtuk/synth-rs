module startup(input clk, rst, d, output y);
    reg q=1;
    always @(posedge clk) begin
        if (rst) q <= 0;
        else q <= d;
    end
    assign y=q;
endmodule

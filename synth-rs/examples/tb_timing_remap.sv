module tb_timing_remap;
    reg clk, a, b, c;
    wire q;
    timing_remap dut(clk, a, b, c, q);
    initial begin
        clk = 0;
        for (integer i = 0; i < 8; i = i + 1) begin
            {a, b, c} = i[2:0];
            #1 clk = 1;
            #1;
            if (q !== (a & b & c))
                $fatal(1, "input %b%b%b produced q=%b", a, b, c, q);
            clk = 0;
        end
        $display("PASS: timing_remap functional model");
    end
endmodule

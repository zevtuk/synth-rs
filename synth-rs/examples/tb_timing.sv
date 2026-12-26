module tb_timing;
    reg clk, a, b;
    wire q, y;
    timing dut(clk, a, b, q, y);
    initial begin
        clk = 0;
        for (integer i = 0; i < 4; i = i + 1) begin
            {a, b} = i[1:0];
            #1 clk = 1;
            #1;
            if (q !== (a & b) || y !== !(a & b))
                $fatal(1, "input %b%b produced q=%b y=%b", a, b, q, y);
            clk = 0;
        end
        $display("PASS: timing functional model");
    end
endmodule

module tb;
    logic [2:0] a;
    logic [4:0] b;
    wire [2:0] x, ax, by;
    wire [4:0] y;
    top
`ifdef OVERRIDE
    #(.D(3))
`endif
    dut(a, b, x, y, ax, by);
    initial begin
        for (int i = 0; i < 256; i++) begin
            {a,b} = i[7:0];
            #1;
            if (x !== (a ^ 3'b001) || y !== (b ^ `MASK) ||
                ax !== 3'd1 || by !== `AW) $fatal(1, "case %0d", i);
        end
        $display("PASS 256");
    end
endmodule

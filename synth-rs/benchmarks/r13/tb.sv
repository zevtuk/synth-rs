module tb;
    localparam W = `WIDTH;
    reg [W-1:0] a;
    wire [W-1:0] y;
    top dut(a, y);
    initial begin
        for (integer i=0; i<(1<<W); i=i+1) begin
            a = i;
            #1;
            if (y !== ~a) $fatal(1, "a=%h y=%h", a, y);
        end
        $display("PASS %0d", 1<<W);
    end
endmodule

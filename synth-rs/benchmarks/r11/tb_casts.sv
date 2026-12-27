module tb_casts;
    logic [3:0] a, b, inc;
    wire [7:0] sx, zx, sum;
    wire less;
    wire [1:0] low;
    casts dut(a,b,sx,zx,sum,less,low);
    initial begin
        for (integer i=0; i<256; i=i+1) begin
            {a,b}=i;
            inc=a+1;
            #1;
            if (sx !== {{4{a[3]}},a} || zx !== {4'b0,b} ||
                sum !== {{4{inc[3]}},inc} || low !== b[1:0] ||
                less !== ((a ^ 4'h8) < (b ^ 4'h8)))
                $fatal(1, "cast mismatch at %d",i);
        end
        $display("PASS: casts 256 vectors");
    end
endmodule

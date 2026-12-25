module tb_datapath;
    reg [31:0] seed;
    reg [15:0] v;
    wire [47:0] y;
    datapath dut(v,y);
    integer signed a,b;
    reg [14:0] product;
    reg [8:0] sum, diff;
    reg [7:0] unary_result;
    initial begin
        seed = 32'h51ab2026;
        repeat (1024) begin
            seed = seed * 1664525 + 1013904223;
            v = seed[31:16];
            a = $signed(v[15:8]);
            b = $signed(v[7:1]);
            product = a*b;
            sum = a+b;
            diff = a-b;
            unary_result = v[0] ? -a : ~a;
            #1;
            if (y !== {product,sum,diff,unary_result,^v[15:8],!b,&v[7:1],product[5:2]})
                $fatal(1,"v=%h got %h",v,y);
        end
        $display("PASS: datapath 1024 vectors");
    end
endmodule

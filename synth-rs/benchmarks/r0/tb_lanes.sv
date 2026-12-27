module tb_lanes;
    reg [3:0] d;
    wire [3:0] y;
    wire parity;
    lanes dut(d,y,parity);
    initial begin
        for(integer i=0;i<16;i=i+1) begin
            d=i; #1;
            if (y !== ~{d[1:0],d[3:2]} || parity !== ^d)
                $fatal(1,"lanes or parity mismatch d=%d",d);
        end
        $display("PASS: lanes 16 vectors");
    end
endmodule

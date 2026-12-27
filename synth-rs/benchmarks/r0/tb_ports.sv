module tb_ports;
    reg [5:0] d;
    wire [7:0] small_out;
    wire [3:0] wide_out;
    wire [1:0] lane;
    ports dut(d,small_out,wide_out,lane);
    initial begin
        for(integer i=0;i<64;i=i+1) begin
            d=i; #1;
            if (small_out !== {4'b0,(d[3:0] ^ {4{d[3]}})} || wide_out !== d[3:0] || lane !== d[3:2])
                $fatal(1,"port or lane mismatch d=%d",d);
        end
        $display("PASS: ports 64 vectors");
    end
endmodule

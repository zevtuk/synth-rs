module tb_mapped_ports;
    reg sel;
    reg [1:0] data;
    wire [6:0] y;
    wire copy;
    mapped_ports dut(._u0(sel), ._n2(data), .y(y), .copy(copy));
    initial begin
        for (integer i=0; i<8; i=i+1) begin
            {sel,data} = i[2:0];
            #1;
            if ({y,copy} !== {1'b1,data[sel],data[0],1'b0,data[sel],sel,1'b1,data[sel]})
                $fatal(1, "unexpected mapped aliases at %d", i);
        end
        $display("PASS: mapped_ports 8 vectors");
    end
endmodule

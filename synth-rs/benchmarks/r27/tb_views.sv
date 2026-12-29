module tb;
    logic [3:0] data;
    logic enable;
    logic [1:0] mix;
    wire [1:0] y;
    wire ack;
    views dut(data,enable,y,ack);
    initial begin
        for (int i=0;i<32;i++) begin
            {enable,data}=i[4:0]; #1;
            mix=data[3:2]^data[1:0];
            if (y !== (enable ? mix : 2'b00) || ack !== (|mix))
                $fatal(1,"modport mismatch %d",i);
        end
        $display("PASS views"); $finish;
    end
endmodule

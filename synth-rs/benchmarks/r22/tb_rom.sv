module tb;
    logic [1:0] addr;
    wire [7:0] y;
    rom dut(addr,y);
    initial begin
        for(int i=0;i<4;i++) begin
            addr=i[1:0]; #1;
            if(y!==(i==0?8'h00:i==1?8'h1f:i==2?8'ha5:8'hff)) $fatal(1,"address %d",i);
        end
        $display("PASS rom"); $finish;
    end
endmodule

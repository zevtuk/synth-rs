module tb;
    reg clk=0, rst;
    reg [3:0] request, acknowledge;
    wire [3:0] grant;
    wire grant_valid;
    wire [1:0] grant_encoded;
    arbiter dut(.*);
    integer count=0;
    task automatic sample(input bit clear, input bit [3:0] req, ack);
        reg [3:0] winner;
        reg [1:0] index;
        begin
            rst=clear;
            request=req;
            acknowledge=ack;
            winner=0;
            index=0;
            for (integer i=0; i<4; i++) begin
                if (!clear && req[i]) begin
                    winner=1<<i;
                    index=i;
                end
            end
            #1; clk=1; #1;
            if (grant!==winner || grant_valid!==(winner!=0) || grant_encoded!==index)
                $fatal(1,"rst=%b req=%h ack=%h grant=%h valid=%b index=%h",rst,req,ack,grant,grant_valid,grant_encoded);
            clk=0;
            count++;
        end
    endtask
    initial begin
        sample(1,15,15);
        for (integer i=0; i<256; i++) begin
            sample(0,i[3:0],i[7:4]);
            sample(1,i[3:0],i[7:4]);
        end
        for (integer i=255; i>=0; i--) sample(0,i[3:0],i[7:4]);
        $display("PASS %0d",count);
    end
endmodule

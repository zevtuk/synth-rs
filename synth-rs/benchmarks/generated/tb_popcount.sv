module tb;
    logic [255:0] data_i;
    wire [8:0] popcount_o;
    cc_popcount dut(.*);
    bit [31:0] rng = 32'h34f621ac;
    bit [255:0] vector;
    integer checks;
    task automatic check_count(input bit [255:0] value);
        integer n;
        begin
            data_i=value;
            n=$countones(value);
            #1;
            if (popcount_o !== n)
                $fatal(1,"input=%h expected=%0d result=%0d",data_i,n,popcount_o);
            checks++;
        end
    endtask
    initial begin
        checks=0;
        vector=0;
        check_count(vector);
        for (integer i=0; i<256; i++) begin
            vector[i]=1;
            check_count(vector);
            check_count(256'b1<<i);
            check_count(~(256'b1<<i));
        end
        repeat (1024) begin
            for (integer i=0; i<8; i++) begin
                rng=rng*1664525+1013904223;
                vector[32*i+:32]=rng;
            end
            check_count(vector);
        end
        $display("PASS %0d",checks);
    end
endmodule

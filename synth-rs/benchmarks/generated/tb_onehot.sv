module tb;
    logic [3:0] d_i;
    wire is_onehot_o;
    cc_onehot dut(.*);
    initial begin
        for (integer i=0; i<16; i++) begin
            d_i=i;
            #1;
            if (is_onehot_o !== (i!=0 && (i & (i-1))==0))
                $fatal(1,"input=%b result=%b",d_i,is_onehot_o);
        end
        $display("PASS 16");
    end
endmodule

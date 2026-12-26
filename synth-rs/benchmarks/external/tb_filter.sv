module tb;
    logic valid_i, ready_i, drop_i;
    wire valid_o, ready_o;
    cc_stream_filter dut(.*);
    initial begin
        for (integer i = 0; i < 8; i++) begin
            {valid_i, ready_i, drop_i} = i[2:0];
            #1;
            if ({valid_o, ready_o} !== {valid_i & ~drop_i, ready_i | drop_i})
                $fatal(1, "inputs=%b outputs=%b", i[2:0], {valid_o, ready_o});
        end
        $display("PASS 8");
    end
endmodule

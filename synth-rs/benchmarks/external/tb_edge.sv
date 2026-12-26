`timescale 1ns/1ps
module tb;
    bit clk_i, rst_ni = 1, valid_i, ack_i;
    wire valid_o;
    cc_edge_propagator_tx dut(.*);
    integer checks;
    bit pending;
    initial begin
        checks = 0;
        // Enumerate every six-cycle request/acknowledge sequence.
        for (integer seq=0; seq<4096; seq++) begin
            #2 rst_ni = 0;
            #1;
            if (valid_o !== 0) $fatal(1,"async reset seq=%0d",seq);
            checks++;
            pending = 0;
            #2 rst_ni = 1;
            for (integer i=0; i<6; i++) begin
                valid_i = seq[2*i];
                ack_i = seq[2*i+1];
                if (i>=2 && seq[2*i-3]) pending = 0;
                if (valid_i) pending = 1;
                #4 clk_i = 1;
                #1;
                if (valid_o !== pending) $fatal(1,"seq=%0d cycle=%0d got=%b",seq,i,valid_o);
                checks++;
                #5 clk_i = 0;
            end
        end
        $display("PASS %0d",checks);
    end
endmodule

module tb;
    logic clk_i, rst_ni, clr_i, flush_i, push_i, pop_i;
    logic [31:0] data_i;
    wire [31:0] data_o;
    wire full_o, empty_o;
    wire [3:0] usage_o;
    cc_fifo dut(.*);
    logic [31:0] items [0:7];
    integer count;
    initial begin
        clk_i = 0;
        rst_ni = 1;
        #1 rst_ni = 0;
        #1 rst_ni = 1;
        count = 0;
        for (int i = 0; i < 1024; i++) begin
            clr_i = i % 61 == 0;
            flush_i = i % 47 == 0;
            push_i = count < 8 && (i % 5 < 3);
            pop_i = count > 0 && (i % 29 >= 13);
            data_i = 32'h9e3779b9 * i;
            #1;
            if (pop_i) begin
                for (int j = 1; j < count; j++) items[j-1] = items[j];
                count = count - 1;
            end
            if (push_i) begin
                items[count] = data_i;
                count = count + 1;
            end
            if (clr_i || flush_i) count = 0;
            clk_i = 1;
            #1;
            if (full_o !== (count == 8) || empty_o !== (count == 0) ||
                usage_o !== count[3:0] || (count > 0 && data_o !== items[0]))
                $fatal(1, "FIFO mismatch at cycle %d", i);
            clk_i = 0;
            #1;
        end
        $display("PASS 1024 cycles");
        $finish;
    end
endmodule

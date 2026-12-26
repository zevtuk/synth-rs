module tb_masked_bank #(parameter W = 8);
    reg clk, rst_n;
    reg [W+W-1:0] data, mask, expected;
    wire [W+W-1:0] q;
    wire low_empty, high_empty;
    reg [31:0] state;
    masked_bank dut(clk, rst_n, data, mask, q, low_empty, high_empty);

    task check;
        begin
            if (q !== expected || low_empty !== (expected[W-1:0] == 0)
                    || high_empty !== (expected[W+W-1:W] == 0))
                $fatal(1, "mask=%h data=%h q=%h expected=%h", mask, data, q, expected);
        end
    endtask

    initial begin
        clk = 0;
        state = 32'hb82d1561;
        for (integer cycle = 0; cycle < 256; cycle = cycle + 1) begin
            rst_n = (cycle % 61 != 0);
            for (integer i = 0; i < W+W; i = i + 1) begin
                state = {state[30:0], state[31]^state[21]^state[1]^state[0]};
                mask[i] = state[0];
                data[i] = state[9];
            end
            case (cycle % 17)
                0: begin mask = '1; data = '1; end
                1: mask = '0;
                2: begin mask = '1; data = '0; data[0] = 1; end
                3: begin mask = '1; data = '0; data[W+W-1] = 1; end
            endcase
            #1;
            if (cycle != 0) check;
            clk = 1;
            for (integer i = 0; i < W+W; i = i + 1)
                if (!rst_n) expected[i] = 0;
                else if (mask[i]) expected[i] = data[i];
            #1 check;
            clk = 0;
        end
        $display("PASS: masked_bank W=%0d cycles=256", W);
    end
endmodule

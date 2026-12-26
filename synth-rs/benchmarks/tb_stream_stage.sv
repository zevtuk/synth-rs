module tb_stream_stage #(parameter W = 8);
    reg clk, rst_n, in_valid, out_ready, full;
    reg [W-1:0] in_data, payload;
    wire in_ready, out_valid;
    wire [W-1:0] out_data;
    integer accepted, sent, stalls, flushed;
    reg [31:0] state;
    stream_stage dut(clk, rst_n, in_valid, out_ready, in_data, in_ready, out_valid, out_data);

    task check;
        begin
            if (out_valid !== full || in_ready !== (!full || out_ready))
                $fatal(1, "handshake mismatch");
            if (full && out_data !== payload)
                $fatal(1, "expected payload %h got %h", payload, out_data);
        end
    endtask

    initial begin
        accepted = 0; sent = 0; stalls = 0; flushed = 0;
        clk = 0; rst_n = 0; in_valid = 0; out_ready = 0; in_data = 0;
        state = 32'h5feab8d1;
        #1 clk = 1;
        #1 full = 0; check;
        for (integer cycle = 0; cycle < 512; cycle = cycle + 1) begin
            clk = 0;
            rst_n = (cycle % 97 != 13);
            out_ready = (cycle % 7 >= 3);
            // Keep the offered word stable during a stall.
            if (!rst_n) in_valid = 0;
            else if (!in_valid) begin
                in_valid = (cycle % 5 != 1);
                for (integer i = 0; i < W; i = i + 1) begin
                    state = {state[30:0], state[31]^state[21]^state[1]^state[0]};
                    in_data[i] = state[0];
                end
            end
            #1 check;
            #1 clk = 1;
            // Independent one-slot queue. Dequeue before enqueue.
            if (!rst_n) begin
                if (full) flushed = flushed + 1;
                full = 0;
            end else begin
                if (full && out_ready) begin
                    full = 0;
                    sent = sent + 1;
                end
                if (!full && in_valid) begin
                    payload = in_data;
                    accepted = accepted + 1;
                    full = 1;
                    #1 in_valid = 0;
                end else if (full && in_valid) stalls = stalls + 1;
            end
            #1 check;
        end
        if (accepted != sent + flushed + full || !stalls || !flushed || !sent)
            $fatal(1, "queue accounting or coverage failure");
        $display("PASS: stream_stage W=%0d accepted=%0d sent=%0d stalls=%0d flushed=%0d",
                 W, accepted, sent, stalls, flushed);
    end
endmodule

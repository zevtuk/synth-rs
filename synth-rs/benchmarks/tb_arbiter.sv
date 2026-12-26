module tb_arbiter #(parameter W = 8);
    reg [W-1:0] req, pattern;
    wire [W-1:0] grant;
    wire busy;
    integer checks;
    reg [31:0] state;
    arbiter dut(req, grant, busy);

    task check(input [W-1:0] requests);
        reg [W-1:0] expected;
        begin
            req = requests;
            expected = 0;
            // Scan in reverse so the lowest active requester wins.
            for (integer i = W-1; i >= 0; i = i - 1)
                if (requests[i]) begin
                    expected = 0;
                    expected[i] = 1;
                end
            #1;
            if (grant !== expected || busy !== (requests != 0))
                $fatal(1, "req=%h expected=%h grant=%h busy=%b", req, expected, grant, busy);
            checks = checks + 1;
        end
    endtask

    initial begin
        checks = 0;
        state = 32'hb6549ea1;
        check('0);
        check('1);
        for (integer i = 0; i < W; i = i + 1) begin
            pattern = 0;
            pattern[i] = 1;
            check(pattern);
            pattern[W-1] = 1;
            check(pattern);
        end
        for (integer v = 0; v < 256; v = v + 1) begin
            for (integer i = 0; i < W; i = i + 1) begin
                state = {state[30:0], state[31]^state[21]^state[1]^state[0]};
                pattern[i] = state[0];
            end
            if (W == 8) check(v);
            else check(pattern);
        end
        $display("PASS: arbiter W=%0d checks=%0d", W, checks);
    end
endmodule

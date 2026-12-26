module tb_tag_match #(parameter W = 8);
    reg [W-1:0] key, tag_a, tag_b, mask;
    wire hit_a, hit_b, multiple;
    integer checks;
    tag_match dut(key, tag_a, tag_b, hit_a, hit_b, multiple);

    task check(input [W-1:0] a, b);
        reg expected_a, expected_b;
        begin
            tag_a = a;
            tag_b = b;
            expected_a = 1;
            expected_b = 1;
            for (integer i = 0; i < W; i = i + 1) begin
                if (a[i] != key[i]) expected_a = 0;
                if (b[i] != key[i]) expected_b = 0;
            end
            #1;
            if ({hit_a, hit_b, multiple} !== {expected_a, expected_b, expected_a & expected_b})
                $fatal(1, "key=%h tags=%h,%h hits=%b%b multiple=%b", key, a, b, hit_a, hit_b, multiple);
            checks = checks + 1;
        end
    endtask

    initial begin
        checks = 0;
        for (integer k = 0; k < 4; k = k + 1) begin
            for (integer i = 0; i < W; i = i + 1)
                key[i] = k < 2 ? k[0] : (k[0] ^ i[0]);
            check(key, key);
            check(~key, ~key);
            for (integer i = 0; i < W; i = i + 1) begin
                mask = 0;
                mask[i] = 1;
                check(key ^ mask, key);
                check(key, key ^ mask);
                check(key ^ mask, key ^ (mask << 1));
            end
        end
        $display("PASS: tag_match W=%0d checks=%0d", W, checks);
    end
endmodule

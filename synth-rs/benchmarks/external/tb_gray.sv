// Both frozen Gray converter defaults are one bit wide.
module tb;
    logic a;
    wire z;
    DUT_MODULE dut(.a_i(a), .z_o(z));
    initial begin
        for (integer i = 0; i < 2; i++) begin
            a = i[0];
            #1;
            if (z !== a) $fatal(1, "a=%b z=%b", a, z);
        end
        $display("PASS 2");
    end
endmodule

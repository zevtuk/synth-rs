module tb;
    logic [3:0] input_unencoded;
    wire output_valid;
    wire [1:0] output_encoded;
    wire [3:0] output_unencoded;
    priority_encoder dut(.*);
    integer winner;
    initial begin
        for (integer i=0; i<16; i++) begin
            input_unencoded=i;
            winner=0;
            for (integer j=0; j<4; j++)
                if (input_unencoded[j]) winner=j;
            #1;
            if (output_valid !== (i!=0) || output_encoded !== winner ||
                output_unencoded !== (1<<winner))
                $fatal(1,"input=%b valid=%b encoded=%b mask=%b",
                       input_unencoded,output_valid,output_encoded,output_unencoded);
        end
        $display("PASS 16");
    end
endmodule

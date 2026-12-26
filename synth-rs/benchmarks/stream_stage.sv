// One-entry elastic buffer with synchronous active-low reset.
// Payload is unspecified when out_valid is low.
module stream_stage #(parameter W = 8)
    (input clk, rst_n, in_valid, out_ready, input [W-1:0] in_data,
     output in_ready, output logic out_valid, output logic [W-1:0] out_data);
    assign in_ready = !out_valid || out_ready;

    always_ff @(posedge clk) begin
        if (!rst_n) out_valid <= 1'b0;
        else out_valid <= in_ready ? in_valid : out_valid;
        if (in_ready && in_valid) out_data <= in_data;
    end
endmodule

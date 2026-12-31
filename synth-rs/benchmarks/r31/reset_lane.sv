module reset_lane(input logic clk, rst_n, input logic [1:0] en,
                  input logic [7:0] data, output logic [7:0] out);
    logic [3:0] q[2];
    assign out = {q[1], q[0]};
    for (genvar i = 0; i < 2; i++) begin : lanes
        always_ff @(posedge clk or negedge rst_n) begin
            if (!rst_n)
                q[i] <= i == 0 ? 4'h5 : 4'ha;
            else if (en[i])
                q[i] <= data[i*4 +: 4];
        end
    end
endmodule

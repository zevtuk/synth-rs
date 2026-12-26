module fsm(input clk, rst_n, go, output logic [1:0] state, output busy);
    always_ff @(posedge clk) begin
        if (!rst_n) state <= 2'd1;
        else case (state)
            2'd1: if (go) state <= 2'd2;
            2'd2: state <= 2'd3;
            2'd3: state <= go ? 2'd2 : 2'd1;
            default: state <= 2'd1;
        endcase
    end
    assign busy = state[1];
endmodule

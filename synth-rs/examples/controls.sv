module controls(input clk, arst, srst_n, hold, input signed d,
                output logic [2:0] count, sample, output logic raw);
    always_ff @(posedge clk or posedge arst)
        if (arst) count <= 3'd6;
        else if (!hold) count <= count + 1'b1;

    always_ff @(posedge clk)
        if (!srst_n) sample <= 3'd3;
        else sample <= d;

    always_ff @(negedge clk) raw <= d;
endmodule

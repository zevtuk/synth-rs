module feedback(input clk, rst, hold, d, output logic q);
    always_ff @(posedge clk or posedge rst)
        if(rst) q <= 1'b0;
        else q <= hold ? q : d;
endmodule

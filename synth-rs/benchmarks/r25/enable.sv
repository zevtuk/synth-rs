// Reduced mapping failure from cc_fifo. The base library lacks this combination.
module enable(input clk,rst_n,en,d,output logic q);
    always_ff @(posedge clk or negedge rst_n)
        if(!rst_n) q<=0;
        else if(en) q<=d;
endmodule

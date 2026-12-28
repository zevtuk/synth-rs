module store(input clk,wa,ra,wb,input [1:0] be,input we,input [15:0] d,e,
             output [15:0] async_q,output logic [15:0] old_q,new_q,held_q);
    logic [15:0] mem [0:1];
    wire [15:0] mask={{8{be[1]}},{8{be[0]}}};
    wire [15:0] next=(d & mask)|(mem[ra] & ~mask);
    assign async_q=mem[ra];
    always_ff @(posedge clk) begin
        if(be[0]) mem[wa][7:0]<=d[7:0];
        if(be[1]) mem[wa][15:8]<=d[15:8];
        if(we) mem[wb]<=e;
        old_q<=mem[ra];
        new_q<=we && wb==ra ? e : wa==ra ? next : mem[ra];
        if(!(we && wb==ra || (|be) && wa==ra)) held_q<=mem[ra];
    end
endmodule

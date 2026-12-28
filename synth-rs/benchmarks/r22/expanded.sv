module store(input clk,wa,ra,wb,input [1:0] be,input we,input [15:0] d,e,
             output [15:0] async_q,output logic [15:0] old_q,new_q,held_q);
    logic [31:0] mem;
    wire [15:0] lo = !we || wb ?
       {(!wa && be[1]) ? d[15:8] : mem[31:24],(!wa && be[0]) ? d[7:0] : mem[23:16]} : e;
    wire [15:0] hi = !we || !wb ?
       {(wa && be[1]) ? d[15:8] : mem[15:8],(wa && be[0]) ? d[7:0] : mem[7:0]} : e;
    assign async_q=ra ? mem[15:0] : mem[31:16];
    always_ff @(posedge clk) begin
        if(we || (|be)) mem<={lo,hi};
        old_q<=async_q;
        new_q<=ra ? hi : lo;
        if((!we || wb!=ra) && (be==0 || wa!=ra))held_q<=async_q;
    end
endmodule

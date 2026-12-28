module decode(input [3:0] a,output logic [1:0] y,output match,miss);
    // synthesis translate_off
    initial $display("simulation only");
    // synthesis translate_on
    (* src="op" *) wire [3:0] op=a;
    always_comb begin
        casez(op)
          4'b1???: y=1;
          4'b?1?0: y=2;
          default: y=0;
        endcase
    end
    assign match=op==?4'b1?01;
    assign miss=op!=?4'b?110;
endmodule

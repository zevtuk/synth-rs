module domain(input clk,rst,en,set_bit,clr,d,output logic q);
    always_ff @(posedge clk or posedge rst)
        if (rst) q<=0;
        else if (clr) q<=0;
        else if (set_bit) q<=1;
        else if (en) q<=d;
endmodule
module domains(input ca,cb,ra,rb,en,set_bit,clr,d,output qa,qb);
    domain u(ca,ra,en,set_bit,clr,d,qa);
    domain v(cb,rb,en,clr,set_bit,qa,qb);
endmodule

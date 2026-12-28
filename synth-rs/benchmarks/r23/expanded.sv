module domains(input ca,cb,ra,rb,en,set_bit,clr,d,output qa,qb);
    logic first,second;
    assign qa=first;
    assign qb=second;
    always_ff @(posedge ca or posedge ra)
        if(ra) first<=0;
        else if(clr||set_bit||en) first<=!clr&&(set_bit||d);
    always_ff @(posedge cb or posedge rb)
        if(rb) second<=0;
        else if(clr||set_bit||en) second<=!set_bit&&(clr||first);
endmodule

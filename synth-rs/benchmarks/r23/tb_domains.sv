module tb;
    logic ca,cb,ra,rb,en,set_bit,clr,d;
    wire qa,qb;
    logic a,b;
    domains dut(ca,cb,ra,rb,en,set_bit,clr,d,qa,qb);
    initial begin
        ca=0;cb=0;ra=0;rb=0;#1;ra=1;rb=1;#1;a=0;b=0;
        for(int i=0;i<1024;i++)begin
            // Load each possible starting state without forcing internal nets.
            {ra,rb}=0;en=1;set_bit=0;clr=0;d=i[9];#1;
            ca=1;#1;ca=0;cb=1;#1;cb=0;d=i[8];#1;ca=1;#1;ca=0;#1;
            a=i[8]; b=i[9];
            {ra,rb,en,set_bit,clr,d}=i[7:2];#1;
            if(ra)a=0;
            if(rb)b=0;
            if({qa,qb}!=={a,b})$fatal(1,"async event %d",i);
            // B samples A before either scheduled update.
            if(i[0] && !rb)b=set_bit?0:clr?1:en?a:b;
            if(i[1] && !ra)a=clr?0:set_bit?1:en?d:a;
            {ca,cb}=i[1:0];#1;
            if({qa,qb}!=={a,b})$fatal(1,"clock event %d",i);
            ca=0;cb=0;#1;
            if(i[0])ra=0;else rb=0;
            #1;ra=0;rb=0;#1;
            if({qa,qb}!=={a,b})$fatal(1,"release %d",i);
        end
        $display("PASS domains");$finish;
    end
endmodule

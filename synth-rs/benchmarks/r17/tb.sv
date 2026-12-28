module tb;
    logic signed [3:0] a;
    logic signed [2:0] b;
    wire signed [3:0] q, r, shifted;
    wire [3:0] uq, ur, power, left;
    wire [6:0] stream, forward;
    wire [5:0] flags;
    operators dut(a,b,q,r,shifted,uq,ur,power,left,stream,forward,flags);
    integer x,y,quot,rem,p;
    initial begin
        for (int i=0;i<128;i++) begin
            {a,b}=i[6:0];
            #1;
            x = i >> 3;
            if (x>=8) x=x-16;
            y = i & 7;
            if (y>=4) y=y-8;
            quot = (y==0) ? 0 : x/y;
            rem = (y==0) ? 0 : x-quot*y;
            p=1;
            for (int j=0;j<(i&7);j++) p=p*x;
            if (q!==quot[3:0] || r!==rem[3:0] || power!==p[3:0] ||
                shifted!==4'(x >>> (i&7)) || left!==4'(x << (i&7)) ||
                uq!==4'((i>>3)/3) || ur!==4'((i>>3)%3) ||
                stream!=={i[1:0],i[3:2],i[5:4],i[6]} || forward!==i[6:0] ||
                flags!=={^i[6:3],i[2:0]!=7,x!=0,x<y,x==y,x!=y})
                $fatal(1,"case %0d q=%h r=%h power=%h shift=%h stream=%b flags=%b",i,q,r,power,shifted,stream,flags);
        end
        $display("PASS 128");
        $finish;
    end
endmodule

module station(input [1:0] a, inout wor [1:0] req, inout wand [1:0] grant,
               output [1:0] seen);
    assign req = a;
    assign grant = ~a;
    assign seen = req ^ {grant[0],grant[1]};
endmodule
module buses(input [1:0] a,b,c, output [1:0] requests,grants,x,y);
    wor [1:0] req;
    wand [1:0] grant;
    station first(a,req,grant,x);
    station second(b,req,grant,y);
    assign req = c;
    assign grant = c;
    assign requests = req;
    assign grants = grant;
endmodule

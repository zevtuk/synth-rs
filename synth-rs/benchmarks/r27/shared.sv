interface shared_link;
    wor [1:0] request;
    modport peer(inout request);
endinterface
module peer(input [1:0] d, shared_link.peer p, output [1:0] seen);
    assign p.request = d;
    assign seen = p.request;
endmodule
module shared(input [1:0] a,b,output [1:0] x,y);
    shared_link link();
    peer u(a,link,x);
    peer v(b,link,y);
endmodule

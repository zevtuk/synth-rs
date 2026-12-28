module filter(input drop,cc_stream_dv.In up,cc_stream_dv.Out down);
    cc_stream_filter gate_valid(up.valid,up.ready,drop,down.valid,down.ready);
    assign down.data=up.data;
endmodule
module interconnect_top(input clk,d,v,r,drop,output ready,valid,data_out);
    cc_stream_dv a(clk),b(clk);
    assign a.data=d;
    assign a.valid=v;
    assign b.ready=r;
    filter u(drop,a,b);
    assign ready=a.ready;
    assign valid=b.valid;
    assign data_out=b.data;
endmodule

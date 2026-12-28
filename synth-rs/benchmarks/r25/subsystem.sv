// Integration harness. The register counter is the unmodified Ibex CSR counter.
module csr_bank(input clk,rst_n,cc_stream_dv.In bus,input capture,addr,inc,
                output [3:0] count,saved);
    wire [63:0] value;
    logic [3:0] history[0:1];
    assign bus.ready = rst_n;
    ibex_counter #(.CounterWidth(4)) perf (
        .clk_i(clk), .rst_ni(rst_n), .counter_inc_i(inc),
        .counterh_we_i(1'b0), .counter_we_i(bus.valid && bus.ready),
        .counter_val_i({28'd0,bus.data}), .counter_val_o(value), .counter_val_upd_o());
    always_ff @(posedge clk) if(capture) history[addr]<=value[3:0];
    assign saved=history[addr];
    assign count=value[3:0];
endmodule
module subsystem(input clk,rst_n,valid,capture,addr,inc,input [3:0] d,
                 output ready,output [3:0] count,saved);
    cc_stream_dv #(.payload_t(logic [3:0])) link(clk);
    assign link.valid=valid;
    assign link.data=d;
    assign ready=link.ready;
    csr_bank u(clk,rst_n,link,capture,addr,inc,count,saved);
endmodule

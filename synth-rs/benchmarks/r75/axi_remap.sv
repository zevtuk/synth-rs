`include "axi/typedef.svh"
module axi_remap(input logic [15:0] addr, input logic valid, ready,
                 output logic [15:0] forwarded, output logic aw_valid, aw_ready);
    typedef logic [15:0] addr_t;
    typedef logic [1:0] id_t;
    typedef logic [31:0] data_t;
    typedef logic [3:0] strb_t;
    typedef logic user_t;
    `AXI_TYPEDEF_ALL(bus, addr_t, id_t, data_t, strb_t, user_t)
    bus_req_t req, changed;
    bus_resp_t rsp, reply;
    always_comb begin
        req = '0;
        req.aw_valid = valid;
        rsp = '0;
        rsp.aw_ready = ready;
    end
    axi_modify_address #(.slv_req_t(bus_req_t), .mst_req_t(bus_req_t),
                         .mst_addr_t(addr_t), .axi_resp_t(bus_resp_t)) remap (
        .slv_req_i(req), .slv_resp_o(reply), .mst_req_o(changed),
        .mst_resp_i(rsp), .mst_aw_addr_i(addr), .mst_ar_addr_i('0));
    assign forwarded = changed.aw.addr;
    assign aw_valid = changed.aw_valid;
    assign aw_ready = reply.aw_ready;
endmodule

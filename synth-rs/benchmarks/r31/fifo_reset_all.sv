// Exercise the upstream generated asynchronous resets without changing the pin.
module fifo_reset_all(
    input logic clk_i, rst_ni, clear_i,
    output logic [1:0] busy_o,
    input logic in_valid_i,
    input logic [31:0] in_addr_i, in_rdata_i,
    input logic in_err_i, cheriot_force_uc_i,
    output logic out_valid_o,
    input logic out_ready_i,
    output logic [31:0] out_addr_o, out_rdata_o,
    output logic out_err_o, out_err_plus2_o
);
    ibex_fetch_fifo #(.ResetAll(1'b1)) dut(.*);
endmodule

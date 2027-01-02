// Exercise upstream package functions with ordinary packed ports.
module axi_response(input logic [1:0] a, b, output logic [1:0] y);
    assign y = axi_pkg::resp_precedence(a, b);
endmodule

module axi_increment(input logic [15:0] addr, input logic [3:0] beat, output logic [15:0] y);
    assign y = axi_pkg::beat_addr(addr, 3'd2, 8'd15, axi_pkg::BURST_INCR, beat);
endmodule

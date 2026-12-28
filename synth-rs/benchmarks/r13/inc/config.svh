`ifndef CONFIG_SVH
`define CONFIG_SVH
`include "logic.svh"
module child(input [`WIDTH-1:0] a, output [`WIDTH-1:0] y);
    assign y = `INVERT(a);
endmodule
`endif

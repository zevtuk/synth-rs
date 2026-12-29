module guard(input a, output y);
`ifndef SYNTHESIS
    // synopsys translate_off
    initial $display("simulation only");
    // synopsys translate_on
`endif
    assign y = a;
endmodule

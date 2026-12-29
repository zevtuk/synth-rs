module membership(input [1:0] state_i, output logic ready_o);
    assign ready_o = !(state_i inside {2'd1, 2'd2});
endmodule

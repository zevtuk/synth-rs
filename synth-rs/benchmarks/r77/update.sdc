create_clock -name v -period 1 clk
set_input_delay -clock v 0 sel
set_input_delay -clock v 0 base
set_input_delay -clock v 0 a
set_input_delay -clock v 0 b
set_output_delay -clock v 0 y
set_output_delay -clock v 0 idx
set_load 0.005 y
set_load 0.005 idx

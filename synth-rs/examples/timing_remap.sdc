create_clock -name core -period 0.30 [get_ports clk]
set_input_delay -clock core 0.08 a
set_input_delay -clock core 0.08 b
set_input_delay -clock core 0.08 c
set_output_delay -clock core 0.01 q
set_load 0.02 q

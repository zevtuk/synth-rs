# Synthetic example in ns and pF.
create_clock -name core -period 2.0 [get_ports clk]
set_input_delay -clock core 0.25 [get_ports a]
set_input_delay -clock core 0.30 [get_ports b]
set_output_delay -clock core 0.40 [get_ports q]
set_output_delay -clock core 0.20 [get_ports y]
set_load 0.04 [get_ports q]
set_load 0.10 [get_ports y]

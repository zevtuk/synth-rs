# Exploratory SG13G2 scenario. Time in ns and capacitance in pF.
create_clock -name root -period 20.0 [get_ports clk_i]

# Keep reset release, test inputs and all external paths visible.
set nonclk [lsearch -all -inline -not -exact [all_inputs] [lindex [get_ports clk_i] 0]]
set_input_delay -clock root -min 0.2 $nonclk
set_input_delay -clock root -max 2.0 $nonclk
set_output_delay -clock root -min -0.2 [all_outputs]
set_output_delay -clock root -max 2.0 [all_outputs]
set_input_transition 0.1 [all_inputs]
set_clock_transition 0.1 [all_clocks]
set_load 0.01 [all_outputs]
set_propagated_clock [all_clocks]

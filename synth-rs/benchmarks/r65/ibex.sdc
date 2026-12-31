# Exploratory SG13G2 scenario. Time in ns and capacitance in pF.
create_clock -name root -period @PERIOD@ [get_ports clk_i]
create_generated_clock -name gated -master_clock root -combinational \
    -source [get_pins __synth_latch0_q_cell_0.gate/A] \
    [get_pins __synth_latch0_q_cell_0.gate/X]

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

read_liberty [lindex [glob sg13*.lib] 0]
foreach lib [lsort [glob -nocomplain RM_*.lib]] { read_liberty $lib }
read_verilog design.v
link_design ibex_top
read_sdc ibex.sdc
if {$::env(MODE) eq "functional"} { set_case_analysis 0 [get_ports test_en_i] }
if {[file exists design.spef]} {
    read_spef design.spef
    report_parasitic_annotation -report_unannotated > annotation.rpt
}
report_clock_properties > clocks.rpt
check_setup -verbose > coverage.rpt
foreach clk {root gated} {
    puts "EDGE $clk [llength [all_registers -clock $clk -edge_triggered]]"
}
report_check_types -max_slew -violators > slew.rpt
report_check_types -max_capacitance -violators > cap.rpt
proc paths {name kind args} {
    report_checks -path_delay $kind -format full_clock_expanded -sort_by_slack \
        -fields {capacitance slew} -digits 6 {*}$args > ${name}_$kind.rpt
}

foreach kind {max min} {
    foreach clock {root gated} { paths $clock $kind -path_group $clock }
    paths async $kind -to [all_registers -async_pins]
    paths latch $kind -to [get_pins __synth_latch0_q_cell_0.hold_en.latch/D]
    foreach pin [get_pins -quiet __synth_sram*.ram/A_CLK] {
        set bank [lindex [split [get_full_name $pin] /] 0]
        foreach role {ADDR DIN MEN WEN REN} {
            paths ${bank}_$role $kind -to [get_pins $bank/A_$role*]
        }
        paths ${bank}_DOUT $kind -from [get_pins $bank/A_DOUT*]
    }
}
foreach clock {root gated} {
    foreach kind {max min} {
        report_checks -path_delay $kind -format json -sort_by_slack -group_path_count 20 -endpoint_path_count 1 -path_group $clock > ${clock}_$kind.json
        report_checks -path_delay $kind -format end -no_line_splits -digits 6 -sort_by_slack -group_path_count 10000 -endpoint_path_count 1 -path_group $clock > ${clock}_$kind.ends
    }
}
puts R79_DONE

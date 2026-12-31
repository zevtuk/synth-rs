# Run from a generated R65 directory with sta -no_init -exit timing.tcl.
read_liberty sg13g2_stdcell_typ_1p20V_25C.lib
foreach lib [lsort [glob -nocomplain RM_*.lib]] { read_liberty $lib }
read_verilog flat.v
link_design ibex_top
read_sdc ibex.sdc
report_clock_properties > clocks.rpt
check_setup -verbose > coverage.rpt
puts "R65 gated [llength [all_registers -clock gated -edge_triggered]]"
puts "R65 SRAMs [llength [get_pins -quiet __synth_sram*.ram/A_CLK]]"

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
puts "R65 complete"

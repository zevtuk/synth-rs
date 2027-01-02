read_liberty [lindex [glob sg13*.lib] 0]
read_verilog design.v
link_design cc_fifo
read_sdc fifo.sdc
read_spef design.spef
report_parasitic_annotation -report_unannotated > annotation.rpt
report_clock_properties > clocks.rpt
check_setup -verbose > coverage.rpt
puts "EDGE root [llength [all_registers -clock root -edge_triggered]]"
foreach kind {max min} {
    report_checks -path_delay $kind -format json -sort_by_slack -group_path_count 20 -endpoint_path_count 1 -path_group root > root_$kind.json
    report_checks -path_delay $kind -format end -no_line_splits -digits 6 -sort_by_slack -group_path_count 10000 -endpoint_path_count 1 -path_group root > root_$kind.ends
}
puts R82_DONE

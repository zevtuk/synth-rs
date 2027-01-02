foreach lib [lsort [glob *typ*.lib]] {read_liberty $lib}
read_db global.odb
read_sdc fifo.sdc
# Constant rails are outside signal routing and extraction.
foreach net [[ord::get_db_block] getNets] {
    if {[$net getSigType] in {POWER GROUND}} {
        puts "IDEAL_RAIL [$net getName]"
        $net setSpecial
    }
}
detailed_route -output_drc drc.rpt -droute_end_iter 12 -verbose 1
write_db routed.odb
write_verilog routed.v
define_process_corner -ext_model_index 0 nominal
extract_parasitics -ext_model_file ../pdk/IHP_rcx_patterns.rules
write_spef routed.spef
puts R79_DONE
